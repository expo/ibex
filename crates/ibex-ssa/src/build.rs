//! Single-pass `.ibc` + `FeedbackSnapshot` -> flat CFG-SSA HIR builder (`LLP 0029` §4).
//!
//! Uses explicit block-parameter SSA over verified `.ibc` bytecode with exact liveness-filtered
//! `DeoptState` snapshots at every speculative guard, backedge fuel check, and cold side exit.
//!
//! Unsupported cold opcodes (e.g., `Proxy`, `ForIn`, `DefineOwn`, `DeleteByVal`, `Construct`)
//! cleanly emit `Terminator::Deopt` so the hot loop stays native while cold paths resume
//! identically in `dispatch.c` via `ibex_jit_deopt_to_interp`.

use crate::abi::{
    BID_MATH_ABS, BID_MATH_FLOOR, BID_MATH_IMUL, BID_MATH_SQRT,
    VAL_ETAG_FALSE, VAL_ETAG_NULL, VAL_ETAG_TRUE, VAL_ETAG_UNDEFINED,
};
use crate::build_cfg::{
    branch_target, compute_bc_block_live_in, decoded_dst_reg, quick_profitability_precheck,
};
use crate::hir::{
    BlockId, CmpOp, DeoptState, HirFunction, HirOp, IntBinOp, NumBinOp, Repr, Terminator, ValId,
    ValueType,
};
use crate::snapshot::{FeedbackSnapshot, IcHint};
use ibex_bc::decode::{DecodedInst, DecodedOp, decode_all};
use ibex_bc::format::{FunctionMeta, ModuleView};
use std::collections::{BTreeMap, BTreeSet};

/// Maximum single-unit `.ibc` bytecode size eligible for SSA compilation (`LLP 0029` §3.5: `>= 16 KiB`).
pub const MAX_SSA_CODE_BYTES: usize = 16 * 1024;
/// Maximum HIR instructions per compiled unit (`LLP 0029` §3.5: `16,384` nodes).
pub const MAX_SSA_HIR_INSTS: usize = 16_384;

/// Configuration knobs for `build_hir` (supports `-d=clobberdead`, specialization toggles, etc.).
#[derive(Copy, Clone, Debug)]
pub struct BuildConfig {
    pub specialize_math: bool,
    pub specialize_str_char_code: bool,
    pub specialize_pic_shapes: bool,
    pub specialize_typed_loops: bool,
}

impl Default for BuildConfig {
    fn default() -> Self {
        Self {
            specialize_math: true,
            specialize_str_char_code: true,
            specialize_pic_shapes: true,
            specialize_typed_loops: true,
        }
    }
}

#[derive(Debug)]
pub enum BuildError {
    TooLarge { code_len: usize },
    HasExceptionHandlers,
    Decode(String),
    TooManyHirNodes,
    NotWorthCompiling,
}

/// Build a flat CFG-SSA `HirFunction` from verified `.ibc` function `fn_id`.
pub fn build_hir(
    view: &ModuleView<'_>,
    fn_id: u32,
    snap: &FeedbackSnapshot,
    cfg: BuildConfig,
) -> Result<HirFunction, BuildError> {
    let meta: FunctionMeta = view
        .function_meta(fn_id)
        .ok_or_else(|| BuildError::Decode(format!("missing fn#{fn_id}")))?;
    if meta.code_len as usize > MAX_SSA_CODE_BYTES {
        return Err(BuildError::TooLarge {
            code_len: meta.code_len as usize,
        });
    }
    if meta.exc_count > 0 {
        // Functions with try/catch handlers are deferred to interpreter for now (zero-risk parity).
        return Err(BuildError::HasExceptionHandlers);
    }
    let code = view
        .function_code(&meta)
        .ok_or_else(|| BuildError::Decode("invalid code slice".into()))?;
    let insts = decode_all(code).map_err(|e| BuildError::Decode(e.to_string()))?;
    if !quick_profitability_precheck(&insts) {
        return Err(BuildError::NotWorthCompiling);
    }

    // 1. Discover basic-block leader PCs.
    let mut leaders = BTreeSet::new();
    leaders.insert(0usize);
    for di in &insts {
        let next_pc = di.pc + di.len;
        if let Some(target) = branch_target(&di.op) {
            leaders.insert(target);
            if next_pc < code.len() {
                leaders.insert(next_pc);
            }
        } else if matches!(
            di.op,
            DecodedOp::Ret(_) | DecodedOp::RetUndef | DecodedOp::Throw(_) | DecodedOp::ThrowError { .. }
        ) && next_pc < code.len()
        {
            leaders.insert(next_pc);
        }
    }

    // 2. Partition decoded instructions into basic blocks and map leader PC -> BlockId.
    let nregs = meta.num_regs as usize;
    let mut hir = HirFunction::new(fn_id, meta.num_regs, meta.num_ics);
    let _ = &tag_all;
    let mut pc_to_bb: BTreeMap<usize, BlockId> = BTreeMap::new();
    let leader_vec: Vec<usize> = leaders.iter().copied().collect();
    for &lpc in &leader_vec {
        let bb = hir.new_block(lpc as u32);
        pc_to_bb.insert(lpc, bb);
    }

    // Group instructions per block.
    let mut bb_insts: Vec<Vec<DecodedInst>> = vec![Vec::new(); leader_vec.len()];
    let mut cur_idx = 0usize;
    for di in insts {
        while cur_idx + 1 < leader_vec.len() && di.pc >= leader_vec[cur_idx + 1] {
            cur_idx += 1;
        }
        bb_insts[cur_idx].push(di);
    }

    // 2b. Compute bytecode register liveness per basic block (via `ibex_bc::spec`) so non-entry
    //     blocks only get SSA block parameters for registers that are ACTUALLY live-in (and `DeoptState`
    //     only snapshots live bytecode registers!). Eliminates 60–80% of wasted phi moves & root spills.
    let bc_live_in = compute_bc_block_live_in(&bb_insts, &pc_to_bb, nregs);
    let mut bb_param_regs: Vec<Vec<u8>> = Vec::with_capacity(leader_vec.len());
    let mut bb_entry_regs: Vec<Vec<ValId>> = Vec::with_capacity(leader_vec.len());

    // 3. Allocate entry registers (only live-in params/regs, plus a single shared `undef_val` for dead slots).
    let entry_bb = BlockId(0);
    let entry_undef = hir.emit(entry_bb, 0, ValueType::ANY_TAGGED, HirOp::ConstTagged(VAL_ETAG_UNDEFINED));
    let mut entry_regs: Vec<ValId> = vec![entry_undef; nregs];
    for r in 0..nregs {
        if r < meta.num_params as usize || bc_live_in[0][r] {
            entry_regs[r] = hir.emit(entry_bb, 0, ValueType::ANY_TAGGED, HirOp::EntryReg(r as u8));
        }
    }
    bb_param_regs.push(Vec::new());
    bb_entry_regs.push(entry_regs);
    for (bi, live_in_row) in bc_live_in.iter().enumerate().take(leader_vec.len()).skip(1) {
        let bb = BlockId(bi as u32);
        let mut pregs = Vec::new();
        let mut reg_vals = vec![entry_undef; nregs];
        for (r, &is_live) in live_in_row.iter().enumerate().take(nregs) {
            if is_live {
                let pv = hir.add_block_param(bb, ValueType::ANY_TAGGED);
                pregs.push(r as u8);
                reg_vals[r] = pv;
            }
        }
        bb_param_regs.push(pregs);
        bb_entry_regs.push(reg_vals);
    }

    // 4. Lower each basic block into SSA HIR.
    // Pre-scan single-def bb0/entry registers for same-module closure & TypedArray hints!
    let (invariant_reg_closure, invariant_reg_ta) =
        crate::build_cfg::scan_bb0_invariant_hints(&bb_insts, nregs, view, snap);

    for bi in 0..leader_vec.len() {
        let bb = BlockId(bi as u32);
        let mut regs = bb_entry_regs[bi].clone();
        // Track known `NativeFn` builtin IDs loaded from `GetById` (e.g. `Math.imul` -> `CallThis2`,
        // `s.charCodeAt` -> `CallThis1`!).
        let mut known_native_fn: Vec<Option<u32>> = vec![None; nregs];
        let mut known_str_method_obj: Vec<Option<u8>> = vec![None; nregs];
        let mut known_str_method_pc: Vec<Option<u32>> = vec![None; nregs];
        let mut known_closure_fn: Vec<Option<u32>> = invariant_reg_closure.clone();
        let mut known_ta_kind: Vec<Option<u8>> = invariant_reg_ta.clone();
        let mut terminated = false;

        for (di_idx, di) in bb_insts[bi].iter().enumerate() {
            if hir.insts.len() > MAX_SSA_HIR_INSTS {
                return Err(BuildError::TooManyHirNodes);
            }
            let pc = di.pc as u32;
            let post_pc = (di.pc + di.len) as u32;
            let mk_deopt = |hir: &mut HirFunction, cur_regs: &[ValId], deopt_pc: u32| -> u32 {
                let mut reg_map = Vec::with_capacity(cur_regs.len());
                for (r, &v) in cur_regs.iter().enumerate() {
                    if v != entry_undef {
                        reg_map.push((r as u8, v));
                    }
                }
                hir.add_deopt(DeoptState {
                    bc_pc: deopt_pc,
                    reg_map,
                })
            };
            let pack_edge_args = |hir: &mut HirFunction, cur_regs: &[ValId], target_bb: BlockId| -> Vec<ValId> {
                bb_param_regs[target_bb.0 as usize]
                    .iter()
                    .map(|&r| ensure_tagged(hir, bb, pc, cur_regs[r as usize]))
                    .collect()
            };
            // Invalidate `known_native_fn[dst]` whenever `dst` is written (re-set below for GetById).
            if let Some(dreg) = decoded_dst_reg(&di.op) {
                known_native_fn[dreg as usize] = None;
                known_str_method_obj[dreg as usize] = None;
                known_str_method_pc[dreg as usize] = None;
                if !matches!(di.op, DecodedOp::Mov { .. } | DecodedOp::LoadCell { .. }) {
                    known_closure_fn[dreg as usize] = None;
                    known_ta_kind[dreg as usize] = None;
                }
            }

            match di.op {
                DecodedOp::Ret(r) => {
                    let v = ensure_tagged(&mut hir, bb, pc, regs[r as usize]);
                    hir.blocks[bi].term = Terminator::Return(v);
                    terminated = true;
                    break;
                }
                DecodedOp::RetUndef => {
                    let u = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::ConstTagged(VAL_ETAG_UNDEFINED));
                    hir.blocks[bi].term = Terminator::Return(u);
                    terminated = true;
                    break;
                }
                DecodedOp::Mov { dst, src } => {
                    regs[dst as usize] = regs[src as usize];
                    known_native_fn[dst as usize] = known_native_fn[src as usize];
                    known_closure_fn[dst as usize] = known_closure_fn[src as usize];
                    known_ta_kind[dst as usize] = known_ta_kind[src as usize];
                }
                DecodedOp::LoadUndef(dst) => {
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::ConstTagged(VAL_ETAG_UNDEFINED));
                }
                DecodedOp::LoadNull(dst) => {
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::ConstTagged(VAL_ETAG_NULL));
                }
                DecodedOp::LoadTrue(dst) => {
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::TAGGED_BOOL, HirOp::ConstTagged(VAL_ETAG_TRUE));
                }
                DecodedOp::LoadFalse(dst) => {
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::TAGGED_BOOL, HirOp::ConstTagged(VAL_ETAG_FALSE));
                }
                DecodedOp::LoadZero(dst) => {
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64(0.0f64.to_bits()));
                }
                DecodedOp::LoadI8 { dst, imm } => {
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64((imm as f64).to_bits()));
                }
                DecodedOp::LoadI32 { dst, imm } => {
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64((imm as f64).to_bits()));
                }
                DecodedOp::LoadConstF64 { dst, idx } => {
                    let fv = view.const_f64(idx).unwrap_or(f64::NAN);
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64(fv.to_bits()));
                }
                DecodedOp::LoadStr { dst, sid } => {
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::TAGGED_STRING, HirOp::LoadStr(sid));
                }
                DecodedOp::LoadGlobal(dst) => {
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::TAGGED_OBJECT, HirOp::LoadGlobal);
                }
                DecodedOp::LoadThis(dst) => {
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::LoadThis);
                }
                DecodedOp::Add { dst, a, b } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let va = regs[a as usize];
                    let vb = regs[b as usize];
                    if hir.val_ty(va).is_known_number() && hir.val_ty(vb).is_known_number() {
                        let fa = unbox_f64(&mut hir, bb, pc, va, deopt);
                        let fb = unbox_f64(&mut hir, bb, pc, vb, deopt);
                        let sum = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Bin { op: NumBinOp::Add, a: fa, b: fb });
                        regs[dst as usize] = sum;
                    } else if hir.val_ty(va).is_known_number() || hir.val_ty(vb).is_known_number() {
                        // One operand is ALREADY a known number (e.g. `sum += buf[i]` where `buf[i]` is
                        // unboxed `LoadTypedArrayElem` -> `F64`, while `sum` is a loop-header BlockParam)!
                        // Speculate numeric addition via `GuardNum` + `F64Bin(Add)`:
                        //  - Unboxes `sum` directly to `F64` across the loop phi (`rules.rs::unbox_f64_block_params`)!
                        //  - On string concat (`"str" + num`), `GuardNum` cleanly deopts to `dispatch.c`!
                        // Only speculate when NOT concatenating with a known `LoadStr`!
                        let other_is_str = hir.val_ty(va).is_known_string() || hir.val_ty(vb).is_known_string();
                        if !other_is_str {
                            let fa = unbox_f64(&mut hir, bb, pc, va, deopt);
                            let fb = unbox_f64(&mut hir, bb, pc, vb, deopt);
                            let sum = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Bin { op: NumBinOp::Add, a: fa, b: fb });
                            regs[dst as usize] = sum;
                        } else {
                            let ta = ensure_tagged(&mut hir, bb, pc, va);
                            let tb = ensure_tagged(&mut hir, bb, pc, vb);
                            regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::TaggedAdd { a: ta, b: tb, deopt });
                        }
                    } else {
                        let ta = ensure_tagged(&mut hir, bb, pc, va);
                        let tb = ensure_tagged(&mut hir, bb, pc, vb);
                        regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::TaggedAdd { a: ta, b: tb, deopt });
                    }
                }
                DecodedOp::AddN { dst, a, b }
                | DecodedOp::Sub { dst, a, b }
                | DecodedOp::SubN { dst, a, b }
                | DecodedOp::Mul { dst, a, b }
                | DecodedOp::MulN { dst, a, b }
                | DecodedOp::Div { dst, a, b }
                | DecodedOp::DivN { dst, a, b }
                | DecodedOp::Mod { dst, a, b } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let fa = unbox_f64(&mut hir, bb, pc, regs[a as usize], deopt);
                    let fb = unbox_f64(&mut hir, bb, pc, regs[b as usize], deopt);
                    let op = match di.op {
                        DecodedOp::AddN { .. } => NumBinOp::Add,
                        DecodedOp::Sub { .. } | DecodedOp::SubN { .. } => NumBinOp::Sub,
                        DecodedOp::Mul { .. } | DecodedOp::MulN { .. } => NumBinOp::Mul,
                        DecodedOp::Div { .. } | DecodedOp::DivN { .. } => NumBinOp::Div,
                        DecodedOp::Mod { .. } => NumBinOp::Mod,
                        _ => unreachable!(),
                    };
                    let res = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Bin { op, a: fa, b: fb });
                    regs[dst as usize] = res;
                }
                DecodedOp::AddI8N { dst, src, imm } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let fa = unbox_f64(&mut hir, bb, pc, regs[src as usize], deopt);
                    let fb = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64((imm as f64).to_bits()));
                    let res = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Bin { op: NumBinOp::Add, a: fa, b: fb });
                    regs[dst as usize] = res;
                }
                DecodedOp::Neg { dst, src } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let fa = unbox_f64(&mut hir, bb, pc, regs[src as usize], deopt);
                    let res = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Neg(fa));
                    regs[dst as usize] = res;
                }
                DecodedOp::BitAnd { dst, a, b }
                | DecodedOp::BitOr { dst, a, b }
                | DecodedOp::BitXor { dst, a, b }
                | DecodedOp::Shl { dst, a, b }
                | DecodedOp::Shr { dst, a, b }
                | DecodedOp::UShr { dst, a, b } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let ia = unbox_i32(&mut hir, bb, pc, regs[a as usize], deopt);
                    let ib = unbox_i32(&mut hir, bb, pc, regs[b as usize], deopt);
                    let iop = match di.op {
                        DecodedOp::BitAnd { .. } => IntBinOp::BitAnd,
                        DecodedOp::BitOr { .. } => IntBinOp::BitOr,
                        DecodedOp::BitXor { .. } => IntBinOp::BitXor,
                        DecodedOp::Shl { .. } => IntBinOp::Shl,
                        DecodedOp::Shr { .. } => IntBinOp::Shr,
                        DecodedOp::UShr { .. } => IntBinOp::UShr,
                        _ => unreachable!(),
                    };
                    if matches!(di.op, DecodedOp::UShr { .. }) {
                        // Unsigned right shift can exceed i32::MAX (e.g. (-1) >>> 0 == 4294967295):
                        // only safe to keep as signed i32 when result fits i32 (handled via deopt if non-zero sign).
                        let deopt_u = mk_deopt(&mut hir, &regs, pc);
                        hir.blocks[bi].term = Terminator::Deopt { deopt: deopt_u };
                        hir.has_cold_deopt = true;
                        terminated = true;
                        break;
                    }
                    let ir = hir.emit(bb, pc, ValueType::UNBOXED_I32, HirOp::I32Bin { op: iop, a: ia, b: ib });
                    regs[dst as usize] = ir;
                }
                DecodedOp::BitAndI8N { dst, src, imm } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let ia = unbox_i32(&mut hir, bb, pc, regs[src as usize], deopt);
                    let ib = hir.emit(bb, pc, ValueType::i32_range(imm as i32, imm as i32), HirOp::ConstI32(imm as i32));
                    let ir = hir.emit(bb, pc, ValueType::UNBOXED_I32, HirOp::I32Bin { op: IntBinOp::BitAnd, a: ia, b: ib });
                    regs[dst as usize] = ir;
                }
                DecodedOp::BitAndU16N { dst, src, imm } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let ia = unbox_i32(&mut hir, bb, pc, regs[src as usize], deopt);
                    let ib = hir.emit(bb, pc, ValueType::i32_range(imm as i32, imm as i32), HirOp::ConstI32(imm as i32));
                    let ir = hir.emit(bb, pc, ValueType::i32_range(0, imm as i32), HirOp::I32Bin { op: IntBinOp::BitAnd, a: ia, b: ib });
                    regs[dst as usize] = ir;
                }
                DecodedOp::ShlI8 { dst, src, imm } | DecodedOp::ShrI8 { dst, src, imm } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let ia = unbox_i32(&mut hir, bb, pc, regs[src as usize], deopt);
                    let sh = (imm & 31) as i32;
                    let ib = hir.emit(bb, pc, ValueType::i32_range(sh, sh), HirOp::ConstI32(sh));
                    let iop = if matches!(di.op, DecodedOp::ShlI8 { .. }) { IntBinOp::Shl } else { IntBinOp::Shr };
                    let ir = hir.emit(bb, pc, ValueType::UNBOXED_I32, HirOp::I32Bin { op: iop, a: ia, b: ib });
                    regs[dst as usize] = ir;
                }
                DecodedOp::BitNot { dst, src } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let ia = unbox_i32(&mut hir, bb, pc, regs[src as usize], deopt);
                    let ir = hir.emit(bb, pc, ValueType::UNBOXED_I32, HirOp::I32BitNot(ia));
                    regs[dst as usize] = ir;
                }
                DecodedOp::Not { dst, src } => {
                    let ts = ensure_tagged(&mut hir, bb, pc, regs[src as usize]);
                    let b = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, HirOp::ToTruthy(ts));
                    let one = hir.emit(bb, pc, ValueType::i32_range(1, 1), HirOp::ConstI32(1));
                    let inv = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, HirOp::I32Bin { op: IntBinOp::BitXor, a: b, b: one });
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::TAGGED_BOOL, HirOp::BoxBool(inv));
                }
                DecodedOp::TypeOf { dst, src } => {
                    let ts = ensure_tagged(&mut hir, bb, pc, regs[src as usize]);
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::TAGGED_STRING, HirOp::TaggedTypeOf(ts));
                }
                DecodedOp::StrictEq { dst, a, b } => {
                    let ta = ensure_tagged(&mut hir, bb, pc, regs[a as usize]);
                    let tb = ensure_tagged(&mut hir, bb, pc, regs[b as usize]);
                    let c = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, HirOp::TaggedStrictEq { a: ta, b: tb });
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::TAGGED_BOOL, HirOp::BoxBool(c));
                }
                DecodedOp::StrictNeq { dst, a, b } => {
                    let ta = ensure_tagged(&mut hir, bb, pc, regs[a as usize]);
                    let tb = ensure_tagged(&mut hir, bb, pc, regs[b as usize]);
                    let c = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, HirOp::TaggedStrictNeq { a: ta, b: tb });
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::TAGGED_BOOL, HirOp::BoxBool(c));
                }
                DecodedOp::Lt { dst, a, b }
                | DecodedOp::Le { dst, a, b }
                | DecodedOp::Gt { dst, a, b }
                | DecodedOp::Ge { dst, a, b } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let fa = unbox_f64(&mut hir, bb, pc, regs[a as usize], deopt);
                    let fb = unbox_f64(&mut hir, bb, pc, regs[b as usize], deopt);
                    let cop = match di.op {
                        DecodedOp::Lt { .. } => CmpOp::Lt,
                        DecodedOp::Le { .. } => CmpOp::Le,
                        DecodedOp::Gt { .. } => CmpOp::Gt,
                        DecodedOp::Ge { .. } => CmpOp::Ge,
                        _ => unreachable!(),
                    };
                    let c = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, HirOp::F64Cmp { op: cop, a: fa, b: fb });
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::TAGGED_BOOL, HirOp::BoxBool(c));
                }
                DecodedOp::Jmp { target } | DecodedOp::Jmp32 { target } => {
                    let is_back = target <= di.pc;
                    if is_back {
                        let deopt = mk_deopt(&mut hir, &regs, target as u32);
                        hir.emit(bb, pc, ValueType::VOID, HirOp::FuelCheck { target_pc: target as u32, deopt });
                    }
                    let tbb = pc_to_bb[&target];
                    let args = pack_edge_args(&mut hir, &regs, tbb);
                    hir.blocks[bi].term = Terminator::Jump { target: tbb, args, is_backedge: is_back };
                    terminated = true;
                    break;
                }
                DecodedOp::JTrue { cond, target } | DecodedOp::JFalse { cond, target } => {
                    let tc = ensure_tagged(&mut hir, bb, pc, regs[cond as usize]);
                    let b = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, HirOp::ToTruthy(tc));
                    let tbb = pc_to_bb[&target];
                    let fbb = pc_to_bb[&(di.pc + di.len)];
                    let is_back = target <= di.pc;
                    let (then_bb, else_bb, then_back, else_back) = if matches!(di.op, DecodedOp::JTrue { .. }) {
                        (tbb, fbb, is_back, false)
                    } else {
                        (fbb, tbb, false, is_back)
                    };
                    let then_args = pack_edge_args(&mut hir, &regs, then_bb);
                    let else_args = pack_edge_args(&mut hir, &regs, else_bb);
                    hir.blocks[bi].term = Terminator::Branch {
                        cond: b,
                        then_bb,
                        then_args,
                        else_bb,
                        else_args,
                        then_backedge: then_back,
                        else_backedge: else_back,
                    };
                    terminated = true;
                    break;
                }
                DecodedOp::JNullish { cond, target } | DecodedOp::JNotNullish { cond, target } => {
                    let tc = ensure_tagged(&mut hir, bb, pc, regs[cond as usize]);
                    let u = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::ConstTagged(VAL_ETAG_UNDEFINED));
                    let n = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::ConstTagged(VAL_ETAG_NULL));
                    let is_u = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, HirOp::TaggedStrictEq { a: tc, b: u });
                    let is_n = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, HirOp::TaggedStrictEq { a: tc, b: n });
                    let is_nullish = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, HirOp::I32Bin { op: IntBinOp::BitOr, a: is_u, b: is_n });
                    let tbb = pc_to_bb[&target];
                    let fbb = pc_to_bb[&(di.pc + di.len)];
                    let is_back = target <= di.pc;
                    let (then_bb, else_bb, then_back, else_back) = if matches!(di.op, DecodedOp::JNullish { .. }) {
                        (tbb, fbb, is_back, false)
                    } else {
                        (fbb, tbb, false, is_back)
                    };
                    let then_args = pack_edge_args(&mut hir, &regs, then_bb);
                    let else_args = pack_edge_args(&mut hir, &regs, else_bb);
                    hir.blocks[bi].term = Terminator::Branch {
                        cond: is_nullish,
                        then_bb,
                        then_args,
                        else_bb,
                        else_args,
                        then_backedge: then_back,
                        else_backedge: else_back,
                    };
                    terminated = true;
                    break;
                }
                DecodedOp::JTypeOf { src, tag, target } => {
                    let ts = ensure_tagged(&mut hir, bb, pc, regs[src as usize]);
                    let cond = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, HirOp::TaggedIsTypeOf { val: ts, tag });
                    let tbb = pc_to_bb[&target];
                    let fbb = pc_to_bb[&(di.pc + di.len)];
                    let then_args = pack_edge_args(&mut hir, &regs, tbb);
                    let else_args = pack_edge_args(&mut hir, &regs, fbb);
                    hir.blocks[bi].term = Terminator::Branch {
                        cond,
                        then_bb: tbb,
                        then_args,
                        else_bb: fbb,
                        else_args,
                        then_backedge: target <= di.pc,
                        else_backedge: false,
                    };
                    terminated = true;
                    break;
                }
                DecodedOp::JLess { a, b, target }
                | DecodedOp::JLessN { a, b, target }
                | DecodedOp::JLeN { a, b, target } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let fa = unbox_f64(&mut hir, bb, pc, regs[a as usize], deopt);
                    let fb = unbox_f64(&mut hir, bb, pc, regs[b as usize], deopt);
                    let cop = if matches!(di.op, DecodedOp::JLeN { .. }) { CmpOp::Le } else { CmpOp::Lt };
                    let cond = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, HirOp::F64Cmp { op: cop, a: fa, b: fb });
                    let tbb = pc_to_bb[&target];
                    let fbb = pc_to_bb[&(di.pc + di.len)];
                    let then_args = pack_edge_args(&mut hir, &regs, tbb);
                    let else_args = pack_edge_args(&mut hir, &regs, fbb);
                    hir.blocks[bi].term = Terminator::Branch {
                        cond,
                        then_bb: tbb,
                        then_args,
                        else_bb: fbb,
                        else_args,
                        then_backedge: target <= di.pc,
                        else_backedge: false,
                    };
                    terminated = true;
                    break;
                }
                DecodedOp::IncAndJLessN { ra, rb, target } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let fa = unbox_f64(&mut hir, bb, pc, regs[ra as usize], deopt);
                    let fb = unbox_f64(&mut hir, bb, pc, regs[rb as usize], deopt);
                    let one = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64(1.0f64.to_bits()));
                    let next_a = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Bin { op: NumBinOp::Add, a: fa, b: one });
                    regs[ra as usize] = next_a;
                    let cond = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, HirOp::F64Cmp { op: CmpOp::Lt, a: next_a, b: fb });
                    let tbb = pc_to_bb[&target];
                    let fbb = pc_to_bb[&(di.pc + di.len)];
                    let then_args = pack_edge_args(&mut hir, &regs, tbb);
                    let else_args = pack_edge_args(&mut hir, &regs, fbb);
                    hir.blocks[bi].term = Terminator::Branch {
                        cond,
                        then_bb: tbb,
                        then_args,
                        else_bb: fbb,
                        else_args,
                        then_backedge: target <= di.pc,
                        else_backedge: false,
                    };
                    terminated = true;
                    break;
                }
                DecodedOp::JStrictEq { a, b, target } | DecodedOp::JStrictNeq { a, b, target } => {
                    let ta = ensure_tagged(&mut hir, bb, pc, regs[a as usize]);
                    let tb = ensure_tagged(&mut hir, bb, pc, regs[b as usize]);
                    let op = if matches!(di.op, DecodedOp::JStrictEq { .. }) {
                        HirOp::TaggedStrictEq { a: ta, b: tb }
                    } else {
                        HirOp::TaggedStrictNeq { a: ta, b: tb }
                    };
                    let cond = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, op);
                    let tbb = pc_to_bb[&target];
                    let fbb = pc_to_bb[&(di.pc + di.len)];
                    let then_args = pack_edge_args(&mut hir, &regs, tbb);
                    let else_args = pack_edge_args(&mut hir, &regs, fbb);
                    hir.blocks[bi].term = Terminator::Branch {
                        cond,
                        then_bb: tbb,
                        then_args,
                        else_bb: fbb,
                        else_args,
                        then_backedge: target <= di.pc,
                        else_backedge: false,
                    };
                    terminated = true;
                    break;
                }
                DecodedOp::JStrictEqI8 { a, imm, target } | DecodedOp::JStrictNeqI8 { a, imm, target } => {
                    let ta = ensure_tagged(&mut hir, bb, pc, regs[a as usize]);
                    let kf = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64((imm as f64).to_bits()));
                    let tb = hir.emit(bb, pc, ValueType::TAGGED_NUMBER, HirOp::BoxF64(kf));
                    let op = if matches!(di.op, DecodedOp::JStrictEqI8 { .. }) {
                        HirOp::TaggedStrictEq { a: ta, b: tb }
                    } else {
                        HirOp::TaggedStrictNeq { a: ta, b: tb }
                    };
                    let cond = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, op);
                    let tbb = pc_to_bb[&target];
                    let fbb = pc_to_bb[&(di.pc + di.len)];
                    let then_args = pack_edge_args(&mut hir, &regs, tbb);
                    let else_args = pack_edge_args(&mut hir, &regs, fbb);
                    hir.blocks[bi].term = Terminator::Branch {
                        cond,
                        then_bb: tbb,
                        then_args,
                        else_bb: fbb,
                        else_args,
                        then_backedge: target <= di.pc,
                        else_backedge: false,
                    };
                    terminated = true;
                    break;
                }
                DecodedOp::GetLength { dst, obj } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let to = ensure_tagged(&mut hir, bb, pc, regs[obj as usize]);
                    // If `to` is already known to be an ASCII inline string (or dominates a charCodeAt site),
                    // `prove.rs` / `InlineStrLen` keeps length unboxed; emit `GetLength` returning tagged number
                    // (and `rules.rs` unboxes it cleanly!).
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::TAGGED_NUMBER, HirOp::GetLength { obj: to, deopt });
                }
                DecodedOp::GetById { dst, obj, atom, ic } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let to = ensure_tagged(&mut hir, bb, pc, regs[obj as usize]);
                    let prop_name = view.string_to_rust(atom as u32);
                    if cfg.specialize_pic_shapes
                        && let Some(&hint) = snap.ic_hints.get(&ic)
                    {
                        match hint {
                            IcHint::MonoOwnInline { shape_id, slot } if shape_id != 0 => {
                                let guarded = hir.emit(
                                    bb,
                                    pc,
                                    ValueType { shape_id, ..ValueType::TAGGED_OBJECT },
                                    HirOp::GuardObjShape {
                                        val: to,
                                        shape_id,
                                        min_inline_cap: slot + 1,
                                        deopt,
                                    },
                                );
                                regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::LoadObjSlot { obj: guarded, slot });
                            }
                            IcHint::MonoOwnOverflow { shape_id, ov_slot } if shape_id != 0 => {
                                let guarded = hir.emit(
                                    bb,
                                    pc,
                                    ValueType { shape_id, ..ValueType::TAGGED_OBJECT },
                                    HirOp::GuardObjShape {
                                        val: to,
                                        shape_id,
                                        min_inline_cap: 0,
                                        deopt,
                                    },
                                );
                                regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::LoadObjOverflowSlot { obj: guarded, ov_slot, deopt });
                            }
                            IcHint::OwnNativeFn { shape_id, slot, is_overflow, builtin_id } => {
                                let guarded = hir.emit(
                                    bb,
                                    pc,
                                    ValueType { shape_id, ..ValueType::TAGGED_OBJECT },
                                    HirOp::GuardObjShape {
                                        val: to,
                                        shape_id,
                                        min_inline_cap: if is_overflow { 0 } else { slot + 1 },
                                        deopt,
                                    },
                                );
                                regs[dst as usize] = if is_overflow {
                                    hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::LoadObjOverflowSlot { obj: guarded, ov_slot: slot, deopt })
                                } else {
                                    hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::LoadObjSlot { obj: guarded, slot })
                                };
                                known_native_fn[dst as usize] = Some(builtin_id);
                            }
                            IcHint::StringMethod { proto_mutation_epoch }
                                if cfg.specialize_str_char_code
                                    && prop_name.as_deref() == Some("charCodeAt") =>
                            {
                                // If `GetById(dst, obj, "charCodeAt")` is paired with a `CallThis1(_, dst, obj, _)`
                                // in this block before `dst` is otherwise read, skip emitting `GetById` completely
                                // (replacing with pure `GuardProtoEpoch` + `GuardInlineAsciiStr`)! Zero PIC lookup!
                                let mut paired_pure_call = false;
                                let mut reads = Vec::new();
                                let mut writes = Vec::new();
                                let mut call_idx_opt = None;
                                for (off, later) in bb_insts[bi][di_idx + 1..].iter().enumerate() {
                                    if let DecodedOp::CallThis1 {
                                        callee: c2,
                                        this_r: t2,
                                        ..
                                    } = later.op
                                        && c2 == dst
                                        && t2 == obj
                                    {
                                        call_idx_opt = Some(di_idx + 1 + off);
                                        break;
                                    }
                                    reads.clear();
                                    writes.clear();
                                    crate::build_cfg::decoded_reg_rw(&later.op, nregs, &mut reads, &mut writes);
                                    if reads.contains(&dst) || writes.contains(&dst) || writes.contains(&obj) {
                                        break;
                                    }
                                }
                                if let Some(call_idx) = call_idx_opt {
                                    // Verify `dst` is NOT read after `call_idx` in this block AND not live-in to any successor
                                    // (or overwritten first) — in `ibex-compile` `CallThis1` ALWAYS uses a fresh temp reg!
                                    let mut used_after = false;
                                    let mut overwritten_after = false;
                                    for later in &bb_insts[bi][call_idx + 1..] {
                                        reads.clear();
                                        writes.clear();
                                        crate::build_cfg::decoded_reg_rw(&later.op, nregs, &mut reads, &mut writes);
                                        if reads.contains(&dst) {
                                            used_after = true;
                                            break;
                                        }
                                        if writes.contains(&dst) {
                                            overwritten_after = true;
                                            break;
                                        }
                                    }
                                    let live_out = if overwritten_after {
                                        false
                                    } else {
                                        // Conservative: check if `dst` is in ANY non-entry block's live-in params?
                                        // Check actual successor blocks of `bi`!
                                        let mut lo = false;
                                        if let Some(last) = bb_insts[bi].last() {
                                            let nxt = last.pc + last.len;
                                            if let Some(t) = branch_target(&last.op)
                                                && let Some(&tb) = pc_to_bb.get(&t)
                                                && bc_live_in[tb.0 as usize][dst as usize]
                                            {
                                                lo = true;
                                            }
                                            if !matches!(last.op, DecodedOp::Jmp { .. } | DecodedOp::Jmp32 { .. } | DecodedOp::Ret(_) | DecodedOp::RetUndef | DecodedOp::Throw(_) | DecodedOp::ThrowError { .. })
                                                && let Some(&fb) = pc_to_bb.get(&nxt)
                                                && bc_live_in[fb.0 as usize][dst as usize]
                                            {
                                                lo = true;
                                            }
                                        }
                                        lo
                                    };
                                    // Also ensure no instruction between `di_idx+1..call_idx` can deopt (only pure arithmetic/mov/const!)
                                    // Wait: if a deopt happens between `di_idx` and `call_idx`, `bc_pc` is before `CallThis1` and `regs[dst]` would need the method!
                                    // Check `call_idx == di_idx + 1` OR every intervening op is pure `AddI8N`/`Load*`/`Mov` — even better, if intervening ops can deopt,
                                    // set `deopt_pc` of `CallThis1` to `pc` (the `GetById` pc!) when `call_idx == di_idx + 1`!
                                    let contiguous_or_safe = bb_insts[bi][di_idx + 1..call_idx].iter().all(|m| {
                                        matches!(
                                            m.op,
                                            DecodedOp::Mov { .. }
                                                | DecodedOp::LoadI8 { .. }
                                                | DecodedOp::LoadI32 { .. }
                                                | DecodedOp::LoadZero(_)
                                                | DecodedOp::LoadConstF64 { .. }
                                        )
                                    });
                                    if !used_after && !live_out && contiguous_or_safe {
                                        paired_pure_call = true;
                                    }
                                }
                                hir.emit(bb, pc, ValueType::VOID, HirOp::GuardProtoEpoch { expected: proto_mutation_epoch, deopt });
                                if paired_pure_call {
                                    hir.emit(bb, pc, ValueType::TAGGED_STRING, HirOp::GuardInlineAsciiStr { val: to, deopt });
                                    regs[dst as usize] = entry_undef;
                                    known_native_fn[dst as usize] = Some(crate::abi::BID_STRING_CHAR_CODE_AT);
                                    known_str_method_obj[dst as usize] = Some(obj);
                                    known_str_method_pc[dst as usize] = Some(pc);
                                } else {
                                    regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::GetById { obj: to, atom, ic, deopt });
                                    known_native_fn[dst as usize] = Some(crate::abi::BID_STRING_CHAR_CODE_AT);
                                    known_str_method_obj[dst as usize] = Some(obj);
                                    known_str_method_pc[dst as usize] = None;
                                }
                            }
                            _ => {
                                regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::GetById { obj: to, atom, ic, deopt });
                            }
                        }
                    } else {
                        regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::GetById { obj: to, atom, ic, deopt });
                    }
                }
                DecodedOp::PutById { obj, val, atom, ic } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let to = ensure_tagged(&mut hir, bb, pc, regs[obj as usize]);
                    let tv = ensure_tagged(&mut hir, bb, pc, regs[val as usize]);
                    if cfg.specialize_pic_shapes
                        && let Some(&IcHint::MonoOwnInline { shape_id, slot }) = snap.ic_hints.get(&ic)
                        && shape_id != 0
                    {
                        let guarded = hir.emit(
                            bb,
                            pc,
                            ValueType { shape_id, ..ValueType::TAGGED_OBJECT },
                            HirOp::GuardObjShape {
                                val: to,
                                shape_id,
                                min_inline_cap: slot + 1,
                                deopt,
                            },
                        );
                        hir.emit(bb, pc, ValueType::VOID, HirOp::StoreObjSlot { obj: guarded, slot, val: tv, deopt });
                    } else {
                        hir.emit(bb, pc, ValueType::VOID, HirOp::PutById { obj: to, val: tv, atom, ic, deopt });
                    }
                }
                DecodedOp::GetGlobalById { dst, atom, ic } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    if cfg.specialize_pic_shapes
                        && let Some(&hint) = snap.ic_hints.get(&ic)
                    {
                        match hint {
                            IcHint::MonoOwnInline { shape_id, slot } if shape_id != 0 => {
                                let g = hir.emit(bb, pc, ValueType::TAGGED_OBJECT, HirOp::LoadGlobal);
                                let guarded = hir.emit(
                                    bb,
                                    pc,
                                    ValueType { shape_id, ..ValueType::TAGGED_OBJECT },
                                    HirOp::GuardObjShape { val: g, shape_id, min_inline_cap: slot + 1, deopt },
                                );
                                regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::LoadObjSlot { obj: guarded, slot });
                            }
                            IcHint::MonoOwnOverflow { shape_id, ov_slot } if shape_id != 0 => {
                                let g = hir.emit(bb, pc, ValueType::TAGGED_OBJECT, HirOp::LoadGlobal);
                                let guarded = hir.emit(
                                    bb,
                                    pc,
                                    ValueType { shape_id, ..ValueType::TAGGED_OBJECT },
                                    HirOp::GuardObjShape { val: g, shape_id, min_inline_cap: 0, deopt },
                                );
                                regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::LoadObjOverflowSlot { obj: guarded, ov_slot, deopt });
                            }
                            _ => {
                                regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::GetGlobalById { atom, ic, deopt });
                            }
                        }
                    } else {
                        regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::GetGlobalById { atom, ic, deopt });
                    }
                }
                DecodedOp::GetByVal { dst, obj, key } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let to = ensure_tagged(&mut hir, bb, pc, regs[obj as usize]);
                    if cfg.specialize_typed_loops
                        && let Some(kind) = known_ta_kind[obj as usize]
                    {
                        let gta = hir.emit(bb, pc, ValueType::TAGGED_OBJECT, HirOp::GuardTypedArray { val: to, kind, deopt });
                        let idx = unbox_i32(&mut hir, bb, pc, regs[key as usize], deopt);
                        let elem = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::LoadTypedArrayElem { ta: gta, idx, kind, deopt });
                        regs[dst as usize] = elem;
                    } else {
                        let tk = ensure_tagged(&mut hir, bb, pc, regs[key as usize]);
                        regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::GetByVal { obj: to, key: tk, deopt });
                    }
                }
                DecodedOp::PutByVal { obj, key, val } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let to = ensure_tagged(&mut hir, bb, pc, regs[obj as usize]);
                    if cfg.specialize_typed_loops
                        && let Some(kind) = known_ta_kind[obj as usize]
                    {
                        let gta = hir.emit(bb, pc, ValueType::TAGGED_OBJECT, HirOp::GuardTypedArray { val: to, kind, deopt });
                        let idx = unbox_i32(&mut hir, bb, pc, regs[key as usize], deopt);
                        let fv = unbox_f64(&mut hir, bb, pc, regs[val as usize], deopt);
                        hir.emit(bb, pc, ValueType::VOID, HirOp::StoreTypedArrayElem { ta: gta, idx, val: fv, kind, deopt });
                    } else {
                        let tk = ensure_tagged(&mut hir, bb, pc, regs[key as usize]);
                        let tv = ensure_tagged(&mut hir, bb, pc, regs[val as usize]);
                        hir.emit(bb, pc, ValueType::VOID, HirOp::PutByVal { obj: to, key: tk, val: tv, deopt });
                    }
                }
                DecodedOp::GetByIdx { dst, obj, idx } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let to = ensure_tagged(&mut hir, bb, pc, regs[obj as usize]);
                    let kf = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64((idx as f64).to_bits()));
                    let tk = hir.emit(bb, pc, ValueType::TAGGED_NUMBER, HirOp::BoxF64(kf));
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::GetByVal { obj: to, key: tk, deopt });
                }
                DecodedOp::PutByIdx { obj, val, idx } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let to = ensure_tagged(&mut hir, bb, pc, regs[obj as usize]);
                    let kf = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64((idx as f64).to_bits()));
                    let tk = hir.emit(bb, pc, ValueType::TAGGED_NUMBER, HirOp::BoxF64(kf));
                    let tv = ensure_tagged(&mut hir, bb, pc, regs[val as usize]);
                    hir.emit(bb, pc, ValueType::VOID, HirOp::PutByVal { obj: to, key: tk, val: tv, deopt });
                }
                DecodedOp::GetUpval { dst, idx } => {
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::GetUpval(idx));
                    if let Some(&cfid) = snap.upval_closures.get(&idx) {
                        known_closure_fn[dst as usize] = Some(cfid);
                    }
                }
                DecodedOp::GetUpvals { dst, start, count } => {
                    for k in 0..count {
                        let ui = start + k;
                        regs[(dst + k) as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::GetUpval(ui));
                        if let Some(&cfid) = snap.upval_closures.get(&ui) {
                            known_closure_fn[(dst + k) as usize] = Some(cfid);
                        }
                    }
                }
                DecodedOp::LoadCell { dst, cell } => {
                    let tc = ensure_tagged(&mut hir, bb, pc, regs[cell as usize]);
                    let hint = known_closure_fn[cell as usize];
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::LoadCell(tc));
                    known_closure_fn[dst as usize] = hint;
                }
                DecodedOp::StoreCell { cell, val } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let tc = ensure_tagged(&mut hir, bb, pc, regs[cell as usize]);
                    let tv = ensure_tagged(&mut hir, bb, pc, regs[val as usize]);
                    hir.emit(bb, pc, ValueType::VOID, HirOp::StoreCell { cell: tc, val: tv, deopt });
                }
                DecodedOp::NewObjectWithBuffer { dst, tid } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::TAGGED_OBJECT, HirOp::AllocObjBuf { tid, deopt });
                }
                DecodedOp::PutOwnBySlot { obj, slot, val } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let to = ensure_tagged(&mut hir, bb, pc, regs[obj as usize]);
                    let tv = ensure_tagged(&mut hir, bb, pc, regs[val as usize]);
                    hir.emit(bb, pc, ValueType::VOID, HirOp::StoreObjSlot { obj: to, slot: slot as u16, val: tv, deopt });
                }
                DecodedOp::NewObject { dst, cap } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::TAGGED_OBJECT, HirOp::AllocObj { cap, deopt });
                }
                DecodedOp::RequireObject { src } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    // RequireObject throws TypeError ONLY if `src` is null or undefined (trivial guard!).
                    let ts = ensure_tagged(&mut hir, bb, pc, regs[src as usize]);
                    let u = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::ConstTagged(VAL_ETAG_UNDEFINED));
                    let n = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::ConstTagged(VAL_ETAG_NULL));
                    let is_u = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, HirOp::TaggedStrictEq { a: ts, b: u });
                    let is_n = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, HirOp::TaggedStrictEq { a: ts, b: n });
                    let bad = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, HirOp::I32Bin { op: IntBinOp::BitOr, a: is_u, b: is_n });
                    let one = hir.emit(bb, pc, ValueType::i32_range(1, 1), HirOp::ConstI32(1));
                    hir.emit(bb, pc, ValueType::VOID, HirOp::GuardBounds { idx: bad, len: one, deopt });
                }
                DecodedOp::NewArrayWithBuffer { dst, tid } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::TAGGED_OBJECT, HirOp::AllocArrBuf { tid, deopt });
                }
                DecodedOp::NewArray { dst, cap } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::TAGGED_OBJECT, HirOp::AllocArr { cap, deopt });
                }
                DecodedOp::ArrayPush { arr, val } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let ta = ensure_tagged(&mut hir, bb, pc, regs[arr as usize]);
                    let tv = ensure_tagged(&mut hir, bb, pc, regs[val as usize]);
                    hir.emit(bb, pc, ValueType::VOID, HirOp::ArrayPush { arr: ta, val: tv, deopt });
                }
                DecodedOp::Construct { dst, base, argc } if argc <= 8 => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let tc = ensure_tagged(&mut hir, bb, pc, regs[base as usize]);
                    let mut cargs = Vec::with_capacity(argc as usize);
                    for k in 0..argc {
                        cargs.push(ensure_tagged(&mut hir, bb, pc, regs[(base + 2 + k) as usize]));
                    }
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::Construct {
                        callee: tc, args: cargs, dst_bc_reg: dst, bc_pc: pc, post_pc, deopt,
                    });
                }
                DecodedOp::Call { dst, base, argc } if argc <= 8 => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let tc = ensure_tagged(&mut hir, bb, pc, regs[base as usize]);
                    let mut raw_args = Vec::with_capacity(argc as usize);
                    for k in 0..argc {
                        raw_args.push(regs[(base + 2 + k) as usize]);
                    }
                    let hint_fn = known_closure_fn[base as usize]
                        .or_else(|| snap.mono_callees.get(&post_pc).copied());
                    if let Some(cfid) = hint_fn
                        && cfid != fn_id
                        && let Some(inlined) = crate::build_inline::try_inline_pure_leaf(
                            &mut hir, view, bb, pc, tc, cfid, &raw_args, deopt,
                        )
                    {
                        regs[dst as usize] = inlined;
                    } else {
                        let tt = ensure_tagged(&mut hir, bb, pc, regs[(base + 1) as usize]);
                        let cargs: Vec<ValId> = raw_args
                            .into_iter()
                            .map(|v| ensure_tagged(&mut hir, bb, pc, v))
                            .collect();
                        regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::Call {
                            callee: tc, this_val: tt, args: cargs, dst_bc_reg: dst, bc_pc: pc, post_pc, deopt,
                        });
                    }
                }
                DecodedOp::Call3 { dst, callee, a0, a1, a2 } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let tc = ensure_tagged(&mut hir, bb, pc, regs[callee as usize]);
                    let hint_fn = known_closure_fn[callee as usize]
                        .or_else(|| snap.mono_callees.get(&post_pc).copied());
                    if let Some(cfid) = hint_fn
                        && cfid != fn_id
                        && let Some(inlined) = crate::build_inline::try_inline_pure_leaf(
                            &mut hir, view, bb, pc, tc, cfid,
                            &[regs[a0 as usize], regs[a1 as usize], regs[a2 as usize]], deopt,
                        )
                    {
                        regs[dst as usize] = inlined;
                    } else {
                        let undef = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::ConstTagged(VAL_ETAG_UNDEFINED));
                        let va0 = ensure_tagged(&mut hir, bb, pc, regs[a0 as usize]);
                        let va1 = ensure_tagged(&mut hir, bb, pc, regs[a1 as usize]);
                        let va2 = ensure_tagged(&mut hir, bb, pc, regs[a2 as usize]);
                        regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::Call {
                            callee: tc, this_val: undef, args: vec![va0, va1, va2], dst_bc_reg: dst, bc_pc: pc, post_pc, deopt,
                        });
                    }
                }
                DecodedOp::Call0 { dst, callee } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let tc = ensure_tagged(&mut hir, bb, pc, regs[callee as usize]);
                    let hint_fn = known_closure_fn[callee as usize]
                        .or_else(|| snap.mono_callees.get(&post_pc).copied());
                    if let Some(cfid) = hint_fn
                        && cfid != fn_id
                        && let Some(inlined) = crate::build_inline::try_inline_pure_leaf(
                            &mut hir, view, bb, pc, tc, cfid, &[], deopt,
                        )
                    {
                        regs[dst as usize] = inlined;
                    } else {
                        let undef = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::ConstTagged(VAL_ETAG_UNDEFINED));
                        regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::Call {
                            callee: tc, this_val: undef, args: Vec::new(), dst_bc_reg: dst, bc_pc: pc, post_pc, deopt,
                        });
                    }
                }
                DecodedOp::Call1 { dst, callee, a0 } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let tc = ensure_tagged(&mut hir, bb, pc, regs[callee as usize]);
                    let hint_fn = known_closure_fn[callee as usize]
                        .or_else(|| snap.mono_callees.get(&post_pc).copied());
                    if let Some(cfid) = hint_fn
                        && cfid != fn_id
                        && let Some(inlined) = crate::build_inline::try_inline_pure_leaf(
                            &mut hir, view, bb, pc, tc, cfid, &[regs[a0 as usize]], deopt,
                        )
                    {
                        regs[dst as usize] = inlined;
                    } else {
                        let undef = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::ConstTagged(VAL_ETAG_UNDEFINED));
                        let va0 = ensure_tagged(&mut hir, bb, pc, regs[a0 as usize]);
                        regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::Call {
                            callee: tc, this_val: undef, args: vec![va0], dst_bc_reg: dst, bc_pc: pc, post_pc, deopt,
                        });
                    }
                }
                DecodedOp::Call2 { dst, callee, a0, a1 } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let tc = ensure_tagged(&mut hir, bb, pc, regs[callee as usize]);
                    // Speculative `Math.pow(x, 2) -> x * x` (huge win on Voronoi `_step` Euclidean distance!).
                    let is_const_two = matches!(
                        hir.inst(regs[a1 as usize]).op,
                        HirOp::ConstF64(b) if f64::from_bits(b) == 2.0
                    );
                    let hint_fn = known_closure_fn[callee as usize]
                        .or_else(|| snap.mono_callees.get(&post_pc).copied());
                    if let Some(cfid) = hint_fn
                        && cfid != fn_id
                        && let Some(inlined) = crate::build_inline::try_inline_pure_leaf(
                            &mut hir, view, bb, pc, tc, cfid,
                            &[regs[a0 as usize], regs[a1 as usize]], deopt,
                        )
                    {
                        regs[dst as usize] = inlined;
                    } else if cfg.specialize_math && is_const_two {
                        // Emit fast guarded `Math.pow(x, 2)` inline (`GuardNativeFn(BID_MATH_POW)` -> `x * x`),
                        // falling back cleanly to `Call2` if callee isn't `Math.pow`!
                        // Note: `Math.pow` is `BuiltinId::MathPow = 98`.
                        let fa = unbox_f64(&mut hir, bb, pc, regs[a0 as usize], deopt);
                        hir.emit(bb, pc, ValueType::VOID, HirOp::GuardNativeFn { val: tc, builtin_id: 98, deopt });
                        let sq = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Bin { op: NumBinOp::Mul, a: fa, b: fa });
                        regs[dst as usize] = sq;
                    } else {
                        let undef = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::ConstTagged(VAL_ETAG_UNDEFINED));
                        let va0 = ensure_tagged(&mut hir, bb, pc, regs[a0 as usize]);
                        let va1 = ensure_tagged(&mut hir, bb, pc, regs[a1 as usize]);
                        regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::Call {
                            callee: tc, this_val: undef, args: vec![va0, va1], dst_bc_reg: dst, bc_pc: pc, post_pc, deopt,
                        });
                    }
                }
                DecodedOp::CallThis0 { dst, callee, this_r } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let tc = ensure_tagged(&mut hir, bb, pc, regs[callee as usize]);
                    let tt = ensure_tagged(&mut hir, bb, pc, regs[this_r as usize]);
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::Call {
                        callee: tc, this_val: tt, args: Vec::new(), dst_bc_reg: dst, bc_pc: pc, post_pc, deopt,
                    });
                }
                DecodedOp::CallThis1 { dst, callee, this_r, a0 } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let tc = ensure_tagged(&mut hir, bb, pc, regs[callee as usize]);
                    if cfg.specialize_str_char_code
                        && known_native_fn[callee as usize] == Some(crate::abi::BID_STRING_CHAR_CODE_AT)
                        && known_str_method_obj[callee as usize] == Some(this_r)
                    {
                        let call_deopt = if let Some(get_pc) = known_str_method_pc[callee as usize] {
                            mk_deopt(&mut hir, &regs, get_pc)
                        } else {
                            deopt
                        };
                        let ts = ensure_tagged(&mut hir, bb, pc, regs[this_r as usize]);
                        let gs = hir.emit(bb, pc, ValueType::TAGGED_STRING, HirOp::GuardInlineAsciiStr { val: ts, deopt: call_deopt });
                        let idx = unbox_i32(&mut hir, bb, pc, regs[a0 as usize], call_deopt);
                        let slen = hir.emit(bb, pc, ValueType::i32_range(0, i32::MAX), HirOp::InlineStrLen(gs));
                        hir.emit(bb, pc, ValueType::VOID, HirOp::GuardBounds { idx, len: slen, deopt: call_deopt });
                        let cu = hir.emit(bb, pc, ValueType::i32_range(0, 255), HirOp::InlineStrCharCode { str_val: gs, idx });
                        regs[dst as usize] = cu;
                    } else if cfg.specialize_math
                        && let Some(bid) = known_native_fn[callee as usize]
                        && matches!(bid, BID_MATH_ABS | BID_MATH_FLOOR | BID_MATH_SQRT)
                    {
                        hir.emit(bb, pc, ValueType::VOID, HirOp::GuardNativeFn { val: tc, builtin_id: bid, deopt });
                        let fa = unbox_f64(&mut hir, bb, pc, regs[a0 as usize], deopt);
                        let res = match bid {
                            BID_MATH_ABS => hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Abs(fa)),
                            BID_MATH_FLOOR => hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Floor(fa)),
                            _ => hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Sqrt(fa)),
                        };
                        regs[dst as usize] = hir.emit(bb, pc, ValueType::TAGGED_NUMBER, HirOp::BoxF64(res));
                    } else {
                        let tt = ensure_tagged(&mut hir, bb, pc, regs[this_r as usize]);
                        let va0 = ensure_tagged(&mut hir, bb, pc, regs[a0 as usize]);
                        regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::Call {
                            callee: tc, this_val: tt, args: vec![va0], dst_bc_reg: dst, bc_pc: pc, post_pc, deopt,
                        });
                    }
                }
                DecodedOp::CallThis2 { dst, callee, this_r, a0, a1 } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let tc = ensure_tagged(&mut hir, bb, pc, regs[callee as usize]);
                    if cfg.specialize_math && known_native_fn[callee as usize] == Some(BID_MATH_IMUL) {
                        hir.emit(bb, pc, ValueType::VOID, HirOp::GuardNativeFn { val: tc, builtin_id: BID_MATH_IMUL, deopt });
                        let ia = unbox_i32(&mut hir, bb, pc, regs[a0 as usize], deopt);
                        let ib = unbox_i32(&mut hir, bb, pc, regs[a1 as usize], deopt);
                        let prod = hir.emit(bb, pc, ValueType::UNBOXED_I32, HirOp::I32Bin { op: IntBinOp::Mul, a: ia, b: ib });
                        regs[dst as usize] = prod;
                    } else {
                        let tt = ensure_tagged(&mut hir, bb, pc, regs[this_r as usize]);
                        let va0 = ensure_tagged(&mut hir, bb, pc, regs[a0 as usize]);
                        let va1 = ensure_tagged(&mut hir, bb, pc, regs[a1 as usize]);
                        regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::Call {
                            callee: tc, this_val: tt, args: vec![va0, va1], dst_bc_reg: dst, bc_pc: pc, post_pc, deopt,
                        });
                    }
                }
                DecodedOp::CallProp1 { dst, obj, a0, atom, ic } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let prop_name = view.string_to_rust(atom as u32);
                    if cfg.specialize_str_char_code
                        && prop_name.as_deref() == Some("charCodeAt")
                        && let Some(&IcHint::StringMethod { proto_mutation_epoch }) = snap.ic_hints.get(&ic)
                    {
                        hir.emit(bb, pc, ValueType::VOID, HirOp::GuardProtoEpoch { expected: proto_mutation_epoch, deopt });
                        let ts = ensure_tagged(&mut hir, bb, pc, regs[obj as usize]);
                        let gs = hir.emit(bb, pc, ValueType::TAGGED_STRING, HirOp::GuardInlineAsciiStr { val: ts, deopt });
                        let idx = unbox_i32(&mut hir, bb, pc, regs[a0 as usize], deopt);
                        let slen = hir.emit(bb, pc, ValueType::i32_range(0, i32::MAX), HirOp::InlineStrLen(gs));
                        hir.emit(bb, pc, ValueType::VOID, HirOp::GuardBounds { idx, len: slen, deopt });
                        let cu = hir.emit(bb, pc, ValueType::i32_range(0, 255), HirOp::InlineStrCharCode { str_val: gs, idx });
                        regs[dst as usize] = cu;
                    } else if cfg.specialize_math
                        && let Some(&IcHint::OwnNativeFn { shape_id, slot, is_overflow, builtin_id }) = snap.ic_hints.get(&ic)
                        && matches!(builtin_id, BID_MATH_ABS | BID_MATH_FLOOR | BID_MATH_SQRT)
                    {
                        let to = ensure_tagged(&mut hir, bb, pc, regs[obj as usize]);
                        let g = hir.emit(bb, pc, ValueType { shape_id, ..ValueType::TAGGED_OBJECT }, HirOp::GuardObjShape {
                            val: to, shape_id, min_inline_cap: if is_overflow { 0 } else { slot + 1 }, deopt,
                        });
                        let nf = if is_overflow {
                            hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::LoadObjOverflowSlot { obj: g, ov_slot: slot, deopt })
                        } else {
                            hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::LoadObjSlot { obj: g, slot })
                        };
                        hir.emit(bb, pc, ValueType::VOID, HirOp::GuardNativeFn { val: nf, builtin_id, deopt });
                        let fa = unbox_f64(&mut hir, bb, pc, regs[a0 as usize], deopt);
                        let res = match builtin_id {
                            BID_MATH_ABS => hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Abs(fa)),
                            BID_MATH_FLOOR => hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Floor(fa)),
                            _ => hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Sqrt(fa)),
                        };
                        regs[dst as usize] = hir.emit(bb, pc, ValueType::TAGGED_NUMBER, HirOp::BoxF64(res));
                    } else if cfg.specialize_math
                        && let Some(&IcHint::ProtoMethod { proto_mutation_epoch, builtin_id }) = snap.ic_hints.get(&ic)
                        && matches!(builtin_id, BID_MATH_ABS | BID_MATH_FLOOR | BID_MATH_SQRT)
                    {
                        hir.emit(bb, pc, ValueType::VOID, HirOp::GuardProtoEpoch { expected: proto_mutation_epoch, deopt });
                        let fa = unbox_f64(&mut hir, bb, pc, regs[a0 as usize], deopt);
                        let res = match builtin_id {
                            BID_MATH_ABS => hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Abs(fa)),
                            BID_MATH_FLOOR => hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Floor(fa)),
                            _ => hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Sqrt(fa)),
                        };
                        regs[dst as usize] = hir.emit(bb, pc, ValueType::TAGGED_NUMBER, HirOp::BoxF64(res));
                    } else {
                        let to = ensure_tagged(&mut hir, bb, pc, regs[obj as usize]);
                        let va0 = ensure_tagged(&mut hir, bb, pc, regs[a0 as usize]);
                        regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::CallProp {
                            obj: to, atom, ic, args: vec![va0], dst_bc_reg: dst, bc_pc: pc, post_pc, deopt,
                        });
                    }
                }
                DecodedOp::CallProp2 { dst, obj, a0, a1, atom, ic } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let prop_name = view.string_to_rust(atom as u32);
                    let is_imul_live = matches!(
                        snap.ic_hints.get(&ic),
                        Some(&IcHint::ProtoMethod { builtin_id: BID_MATH_IMUL, .. })
                            | Some(&IcHint::OwnNativeFn { builtin_id: BID_MATH_IMUL, .. })
                    );
                    if cfg.specialize_math && is_imul_live && prop_name.as_deref() == Some("imul") {
                        match snap.ic_hints.get(&ic) {
                            Some(&IcHint::ProtoMethod { proto_mutation_epoch, .. }) => {
                                hir.emit(bb, pc, ValueType::VOID, HirOp::GuardProtoEpoch { expected: proto_mutation_epoch, deopt });
                            }
                            Some(&IcHint::OwnNativeFn { shape_id, slot, is_overflow, .. }) => {
                                let to = ensure_tagged(&mut hir, bb, pc, regs[obj as usize]);
                                let g = hir.emit(bb, pc, ValueType { shape_id, ..ValueType::TAGGED_OBJECT }, HirOp::GuardObjShape {
                                    val: to, shape_id, min_inline_cap: if is_overflow { 0 } else { slot + 1 }, deopt,
                                });
                                let nf = if is_overflow {
                                    hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::LoadObjOverflowSlot { obj: g, ov_slot: slot, deopt })
                                } else {
                                    hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::LoadObjSlot { obj: g, slot })
                                };
                                hir.emit(bb, pc, ValueType::VOID, HirOp::GuardNativeFn { val: nf, builtin_id: BID_MATH_IMUL, deopt });
                            }
                            _ => {}
                        }
                        let ia = unbox_i32(&mut hir, bb, pc, regs[a0 as usize], deopt);
                        let ib = unbox_i32(&mut hir, bb, pc, regs[a1 as usize], deopt);
                        let prod = hir.emit(bb, pc, ValueType::UNBOXED_I32, HirOp::I32Bin { op: IntBinOp::Mul, a: ia, b: ib });
                        regs[dst as usize] = prod;
                    } else {
                        let to = ensure_tagged(&mut hir, bb, pc, regs[obj as usize]);
                        let va0 = ensure_tagged(&mut hir, bb, pc, regs[a0 as usize]);
                        let va1 = ensure_tagged(&mut hir, bb, pc, regs[a1 as usize]);
                        regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::CallProp {
                            obj: to, atom, ic, args: vec![va0, va1], dst_bc_reg: dst, bc_pc: pc, post_pc, deopt,
                        });
                    }
                }
                DecodedOp::CallProp0 { dst, obj, atom, ic } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let to = ensure_tagged(&mut hir, bb, pc, regs[obj as usize]);
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::CallProp {
                        obj: to, atom, ic, args: Vec::new(), dst_bc_reg: dst, bc_pc: pc, post_pc, deopt,
                    });
                }
                DecodedOp::CallBuiltin { dst, bid, base, argc }
                    if bid == crate::abi::C_BID_BIGINT_STEP && argc == 2 =>
                {
                    // `BID_BIGINT_STEP` (`for (i++)` loop step): fast `f64` add when both operands are numbers!
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let fa = unbox_f64(&mut hir, bb, pc, regs[base as usize], deopt);
                    let fb = unbox_f64(&mut hir, bb, pc, regs[(base + 1) as usize], deopt);
                    regs[dst as usize] = hir.emit(
                        bb,
                        pc,
                        ValueType::UNBOXED_F64,
                        HirOp::F64Bin { op: NumBinOp::Add, a: fa, b: fb },
                    );
                }
                _ => {
                    // Clean cold deopt fallback for unsupported opcodes (preserves 100% semantics!).
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    hir.has_cold_deopt = true;
                    hir.declined_ops.push(di.opcode);
                    hir.blocks[bi].term = Terminator::Deopt { deopt };
                    terminated = true;
                    break;
                }
            }
        }

        if !terminated {
            let fallthrough_pc = bb_insts[bi].last().map_or(leader_vec[bi], |d| d.pc + d.len);
            if let Some(&tbb) = pc_to_bb.get(&fallthrough_pc) {
                let pc = fallthrough_pc as u32;
                let args: Vec<ValId> = bb_param_regs[tbb.0 as usize]
                    .iter()
                    .map(|&r| ensure_tagged(&mut hir, bb, pc, regs[r as usize]))
                    .collect();
                hir.blocks[bi].term = Terminator::Jump {
                    target: tbb,
                    args,
                    is_backedge: false,
                };
            } else {
                let u = hir.emit(bb, fallthrough_pc as u32, ValueType::ANY_TAGGED, HirOp::ConstTagged(VAL_ETAG_UNDEFINED));
                hir.blocks[bi].term = Terminator::Return(u);
            }
        }
    }

    // Store per-block parameter bytecode register mapping so backedge fuel pauses spill to exact `fp->regs[r]`.
    hir.block_param_bc_regs = bb_param_regs;

    // Only compile functions that can actually benefit from native execution!
    // Heuristic: skip cold top-level scripts / entry wrappers with zero loops unless small pure leaf,
    // and skip functions whose entry block immediately deopts before doing any useful work.
    if matches!(hir.blocks[0].term, Terminator::Deopt { .. }) && hir.blocks[0].insts.len() <= nregs + 2 {
        return Err(BuildError::NotWorthCompiling);
    }
    // Check if the function has a large ratio of declined cold opcodes (e.g. heavy Proxy/DefineOwn/CallBuiltin
    // functions like `executeQuerySpec` or `parse` glue) — skip compiling functions with >0 declined opcodes
    // on the main straight-line path when there are no hot native loops.
    let has_native_loop = hir.blocks.iter().any(|b| match b.term {
        Terminator::Jump { is_backedge, .. } => is_backedge,
        Terminator::Branch {
            then_backedge,
            else_backedge,
            ..
        } => then_backedge || else_backedge,
        _ => false,
    });
    if !has_native_loop && hir.has_cold_deopt {
        return Err(BuildError::NotWorthCompiling);
    }

    // Profitability check: keep `dispatch.c` for call-heavy/glue functions where C computed-goto
    // already beats JIT->C helper bounce overhead, while ALWAYS compiling genuine compute loops
    // (numeric, bitwise, string `charCodeAt`, array/TypedArray loops) and pure math kernels!
    // Crucially, distinguish calls/helpers INSIDE a loop from one-time setup calls outside loops
    // (e.g. `new Uint8Array(16M); buf.fill(3); for (let i = 0; i < buf.length; i++) sum += buf[i];`)!
    let mut loop_block_set = vec![false; hir.blocks.len()];
    for (bi, b) in hir.blocks.iter().enumerate() {
        let mut mark_target = |t: BlockId| {
            let ti = t.0 as usize;
            if ti <= bi {
                for slot in loop_block_set.iter_mut().take(bi + 1).skip(ti) {
                    *slot = true;
                }
            }
        };
        match b.term {
            Terminator::Jump { target, is_backedge: true, .. } => mark_target(target),
            Terminator::Branch {
                then_bb,
                else_bb,
                then_backedge,
                else_backedge,
                ..
            } => {
                if then_backedge {
                    mark_target(then_bb);
                }
                if else_backedge {
                    mark_target(else_bb);
                }
            }
            _ => {}
        }
    }

    let mut native_ops = 0usize;
    let mut pure_compute_ops = 0usize;
    let mut helper_ops = 0usize;
    let mut call_ops = 0usize;
    let mut loop_native_ops = 0usize;
    let mut loop_call_ops = 0usize;
    for (bi, b) in hir.blocks.iter().enumerate() {
        let in_loop = loop_block_set[bi];
        for &iid in &b.insts {
            let inst = &hir.insts[iid.0 as usize];
            if inst.dead {
                continue;
            }
            match inst.op {
                HirOp::F64Bin { .. }
                | HirOp::F64Neg(_)
                | HirOp::F64Abs(_)
                | HirOp::F64Sqrt(_)
                | HirOp::F64Cmp { .. }
                | HirOp::I32Bin { .. }
                | HirOp::I32BitNot(_)
                | HirOp::I32Cmp { .. }
                | HirOp::InlineStrCharCode { .. } => {
                    native_ops += 1;
                    pure_compute_ops += 1;
                    if in_loop {
                        loop_native_ops += 1;
                    }
                }
                HirOp::LoadObjSlot { .. }
                | HirOp::StoreObjSlot { .. }
                | HirOp::AllocObjBuf { .. }
                | HirOp::GetByVal { .. }
                | HirOp::PutByVal { .. } => {
                    native_ops += 1;
                    if in_loop {
                        loop_native_ops += 1;
                    }
                }
                HirOp::Call { .. } | HirOp::CallProp { .. } | HirOp::Construct { .. } => {
                    helper_ops += 1;
                    call_ops += 1;
                    if in_loop {
                        loop_call_ops += 1;
                    }
                }
                HirOp::GetById { .. }
                | HirOp::PutById { .. }
                | HirOp::GetGlobalById { .. }
                | HirOp::AllocObj { .. }
                | HirOp::AllocArr { .. }
                | HirOp::AllocArrBuf { .. }
                | HirOp::ArrayPush { .. }
                | HirOp::StoreCell { .. } => helper_ops += 1,
                _ => {}
            }
        }
    }
    let has_pure_hot_loop = has_native_loop && loop_call_ops == 0 && loop_native_ops >= 3;
    if !has_pure_hot_loop {
        if (helper_ops > 0 && helper_ops * 2 > native_ops) || (meta.code_len > 2048 && helper_ops >= 8) {
            return Err(BuildError::NotWorthCompiling);
        }
        // Decline call-heavy dynamic-dispatch loops (e.g. Prettier AST walker `jt2`, XML `compress`,
        // PostCSS `raw`) that do almost zero numeric/bitwise/charCode compute — those are dominated by
        // C helper / polymorphic calls where `dispatch.c` has zero register-save/FFI overhead!
        if call_ops > 0 && pure_compute_ops < call_ops * 3 {
            return Err(BuildError::NotWorthCompiling);
        }
        if !has_native_loop && (native_ops < 4 || call_ops > 0) {
            return Err(BuildError::NotWorthCompiling);
        }
    }

    hir.recompute_preds();
    Ok(hir)
}

fn ensure_tagged(hir: &mut HirFunction, bb: BlockId, pc: u32, v: ValId) -> ValId {
    match hir.val_ty(v).repr {
        Repr::Tagged => v,
        Repr::F64 => hir.emit(bb, pc, ValueType::TAGGED_NUMBER, HirOp::BoxF64(v)),
        Repr::I32 => {
            let f = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::I32ToF64(v));
            hir.emit(bb, pc, ValueType::TAGGED_NUMBER, HirOp::BoxF64(f))
        }
        Repr::Bool => hir.emit(bb, pc, ValueType::TAGGED_BOOL, HirOp::BoxBool(v)),
        Repr::RawPtr | Repr::Void => v,
    }
}

fn unbox_f64(hir: &mut HirFunction, bb: BlockId, pc: u32, v: ValId, deopt: u32) -> ValId {
    match hir.val_ty(v).repr {
        Repr::F64 => v,
        Repr::I32 => hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::I32ToF64(v)),
        _ => {
            let tv = ensure_tagged(hir, bb, pc, v);
            hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::GuardNum { val: tv, deopt })
        }
    }
}

fn unbox_i32(hir: &mut HirFunction, bb: BlockId, pc: u32, v: ValId, deopt: u32) -> ValId {
    match hir.val_ty(v).repr {
        Repr::I32 => v,
        Repr::F64 => hir.emit(bb, pc, ValueType::UNBOXED_I32, HirOp::F64ToI32(v)),
        _ => {
            let f = unbox_f64(hir, bb, pc, v, deopt);
            hir.emit(bb, pc, ValueType::UNBOXED_I32, HirOp::F64ToI32(f))
        }
    }
}

fn tag_all(hir: &mut HirFunction, bb: BlockId, pc: u32, regs: &[ValId]) -> Vec<ValId> {
    regs.iter().map(|&v| ensure_tagged(hir, bb, pc, v)).collect()
}
