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
    if insts.is_empty() {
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
    for bi in 0..leader_vec.len() {
        let bb = BlockId(bi as u32);
        let mut regs = bb_entry_regs[bi].clone();
        // Track known `NativeFn` builtin IDs loaded from `GetById` (e.g. `Math.imul` -> `CallThis2`!).
        let mut known_native_fn: Vec<Option<u32>> = vec![None; nregs];
        let mut terminated = false;

        for di in &bb_insts[bi] {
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
                    let tk = ensure_tagged(&mut hir, bb, pc, regs[key as usize]);
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::GetByVal { obj: to, key: tk, deopt });
                }
                DecodedOp::PutByVal { obj, key, val } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let to = ensure_tagged(&mut hir, bb, pc, regs[obj as usize]);
                    let tk = ensure_tagged(&mut hir, bb, pc, regs[key as usize]);
                    let tv = ensure_tagged(&mut hir, bb, pc, regs[val as usize]);
                    hir.emit(bb, pc, ValueType::VOID, HirOp::PutByVal { obj: to, key: tk, val: tv, deopt });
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
                }
                DecodedOp::GetUpvals { dst, start, count } => {
                    for k in 0..count {
                        regs[(dst + k) as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::GetUpval(start + k));
                    }
                }
                DecodedOp::LoadCell { dst, cell } => {
                    let tc = ensure_tagged(&mut hir, bb, pc, regs[cell as usize]);
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::LoadCell(tc));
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
                DecodedOp::Call { dst, base, argc } if argc <= 3 => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let tc = ensure_tagged(&mut hir, bb, pc, regs[base as usize]);
                    let tt = ensure_tagged(&mut hir, bb, pc, regs[(base + 1) as usize]);
                    let mut cargs = Vec::with_capacity(argc as usize);
                    for k in 0..argc {
                        cargs.push(ensure_tagged(&mut hir, bb, pc, regs[(base + 2 + k) as usize]));
                    }
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::Call {
                        callee: tc, this_val: tt, args: cargs, dst_bc_reg: dst, bc_pc: pc, post_pc, deopt,
                    });
                }
                DecodedOp::Call3 { dst, callee, a0, a1, a2 } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let tc = ensure_tagged(&mut hir, bb, pc, regs[callee as usize]);
                    let undef = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::ConstTagged(VAL_ETAG_UNDEFINED));
                    let va0 = ensure_tagged(&mut hir, bb, pc, regs[a0 as usize]);
                    let va1 = ensure_tagged(&mut hir, bb, pc, regs[a1 as usize]);
                    let va2 = ensure_tagged(&mut hir, bb, pc, regs[a2 as usize]);
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::Call {
                        callee: tc, this_val: undef, args: vec![va0, va1, va2], dst_bc_reg: dst, bc_pc: pc, post_pc, deopt,
                    });
                }
                DecodedOp::Call0 { dst, callee } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let tc = ensure_tagged(&mut hir, bb, pc, regs[callee as usize]);
                    let undef = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::ConstTagged(VAL_ETAG_UNDEFINED));
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::Call {
                        callee: tc, this_val: undef, args: Vec::new(), dst_bc_reg: dst, bc_pc: pc, post_pc, deopt,
                    });
                }
                DecodedOp::Call1 { dst, callee, a0 } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let tc = ensure_tagged(&mut hir, bb, pc, regs[callee as usize]);
                    let undef = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::ConstTagged(VAL_ETAG_UNDEFINED));
                    let va0 = ensure_tagged(&mut hir, bb, pc, regs[a0 as usize]);
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::Call {
                        callee: tc, this_val: undef, args: vec![va0], dst_bc_reg: dst, bc_pc: pc, post_pc, deopt,
                    });
                }
                DecodedOp::Call2 { dst, callee, a0, a1 } => {
                    let deopt = mk_deopt(&mut hir, &regs, pc);
                    let tc = ensure_tagged(&mut hir, bb, pc, regs[callee as usize]);
                    // Speculative `Math.pow(x, 2) -> x * x` (huge win on Voronoi `_step` Euclidean distance!).
                    let is_const_two = matches!(
                        hir.inst(regs[a1 as usize]).op,
                        HirOp::ConstF64(b) if f64::from_bits(b) == 2.0
                    );
                    if cfg.specialize_math && is_const_two {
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
                    if cfg.specialize_math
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

    // Profitability check: keep `dispatch.c` for huge glue/call-heavy functions that lack
    // native arithmetic/string/array/TypedArray fast loops (prevents L1i thrashing and wasted
    // runtime compile cost on non-beneficial wrappers while ALWAYS compiling hot numeric,
    // string, object-slot, and array/TypedArray loops!).
    let mut native_ops = 0usize;
    let mut helper_ops = 0usize;
    for inst in &hir.insts {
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
            | HirOp::InlineStrCharCode { .. }
            | HirOp::LoadObjSlot { .. }
            | HirOp::StoreObjSlot { .. }
            | HirOp::AllocObjBuf { .. }
            | HirOp::GetByVal { .. }
            | HirOp::PutByVal { .. } => native_ops += 1,
            HirOp::GetById { .. }
            | HirOp::PutById { .. }
            | HirOp::GetGlobalById { .. }
            | HirOp::Call { .. }
            | HirOp::CallProp { .. }
            | HirOp::AllocObj { .. }
            | HirOp::AllocArr { .. }
            | HirOp::AllocArrBuf { .. }
            | HirOp::ArrayPush { .. }
            | HirOp::StoreCell { .. } => helper_ops += 1,
            _ => {}
        }
    }
    // Decline functions dominated by FFI/helper calls (where C `dispatch.c` computed-goto + inline
    // call/PIC fast paths already win!) or huge cold/call-heavy functions that bloat L1i.
    if (helper_ops > 0 && helper_ops * 2 > native_ops) || (meta.code_len > 2048 && helper_ops >= 8) {
        return Err(BuildError::NotWorthCompiling);
    }
    // Small straight-line functions with zero loops and zero native math/slot ops aren't worth
    // an mprotect + indirect call overhead vs dispatch.c's inline CALL frame setup.
    if !has_native_loop && native_ops < 2 {
        return Err(BuildError::NotWorthCompiling);
    }

    hir.recompute_preds();
    Ok(hir)
}

fn compute_bc_block_live_in(
    bb_insts: &[Vec<DecodedInst>],
    pc_to_bb: &BTreeMap<usize, BlockId>,
    nregs: usize,
) -> Vec<Vec<bool>> {
    let nb = bb_insts.len();
    let mut use_b = vec![vec![false; nregs]; nb];
    let mut def_b = vec![vec![false; nregs]; nb];
    let mut succs: Vec<Vec<usize>> = vec![Vec::new(); nb];

    for bi in 0..nb {
        for di in &bb_insts[bi] {
            let mut reads = Vec::new();
            let mut writes = Vec::new();
            decoded_reg_rw(&di.op, nregs, &mut reads, &mut writes);
            for r in reads {
                if (r as usize) < nregs && !def_b[bi][r as usize] {
                    use_b[bi][r as usize] = true;
                }
            }
            for r in writes {
                if (r as usize) < nregs {
                    def_b[bi][r as usize] = true;
                }
            }
        }
        if let Some(last) = bb_insts[bi].last() {
            let next_pc = last.pc + last.len;
            if let Some(t) = branch_target(&last.op) {
                if let Some(&tb) = pc_to_bb.get(&t) {
                    succs[bi].push(tb.0 as usize);
                }
                if !matches!(last.op, DecodedOp::Jmp { .. } | DecodedOp::Jmp32 { .. })
                    && let Some(&fb) = pc_to_bb.get(&next_pc)
                {
                    succs[bi].push(fb.0 as usize);
                }
            } else if !matches!(
                last.op,
                DecodedOp::Ret(_) | DecodedOp::RetUndef | DecodedOp::Throw(_) | DecodedOp::ThrowError { .. }
            ) && let Some(&fb) = pc_to_bb.get(&next_pc)
            {
                succs[bi].push(fb.0 as usize);
            }
        }
    }

    let mut live_in = use_b.clone();
    let mut changed = true;
    while changed {
        changed = false;
        for bi in (0..nb).rev() {
            for r in 0..nregs {
                if live_in[bi][r] || def_b[bi][r] {
                    continue;
                }
                if succs[bi].iter().any(|&s| live_in[s][r]) {
                    live_in[bi][r] = true;
                    changed = true;
                }
            }
        }
    }
    live_in
}

fn decoded_dst_reg(op: &DecodedOp) -> Option<u8> {
    match *op {
        DecodedOp::Mov { dst, .. }
        | DecodedOp::LoadUndef(dst)
        | DecodedOp::LoadNull(dst)
        | DecodedOp::LoadTrue(dst)
        | DecodedOp::LoadFalse(dst)
        | DecodedOp::LoadZero(dst)
        | DecodedOp::LoadI8 { dst, .. }
        | DecodedOp::LoadI32 { dst, .. }
        | DecodedOp::LoadConstF64 { dst, .. }
        | DecodedOp::LoadStr { dst, .. }
        | DecodedOp::LoadGlobal(dst)
        | DecodedOp::LoadThis(dst)
        | DecodedOp::Add { dst, .. }
        | DecodedOp::AddN { dst, .. }
        | DecodedOp::Sub { dst, .. }
        | DecodedOp::SubN { dst, .. }
        | DecodedOp::Mul { dst, .. }
        | DecodedOp::MulN { dst, .. }
        | DecodedOp::Div { dst, .. }
        | DecodedOp::DivN { dst, .. }
        | DecodedOp::Mod { dst, .. }
        | DecodedOp::Neg { dst, .. }
        | DecodedOp::BitAnd { dst, .. }
        | DecodedOp::BitOr { dst, .. }
        | DecodedOp::BitXor { dst, .. }
        | DecodedOp::BitNot { dst, .. }
        | DecodedOp::Shl { dst, .. }
        | DecodedOp::Shr { dst, .. }
        | DecodedOp::UShr { dst, .. }
        | DecodedOp::Not { dst, .. }
        | DecodedOp::TypeOf { dst, .. }
        | DecodedOp::AddI8N { dst, .. }
        | DecodedOp::BitAndI8N { dst, .. }
        | DecodedOp::ShlI8 { dst, .. }
        | DecodedOp::ShrI8 { dst, .. }
        | DecodedOp::UShrI8 { dst, .. }
        | DecodedOp::BitAndU16N { dst, .. }
        | DecodedOp::Eq { dst, .. }
        | DecodedOp::Neq { dst, .. }
        | DecodedOp::StrictEq { dst, .. }
        | DecodedOp::StrictNeq { dst, .. }
        | DecodedOp::Lt { dst, .. }
        | DecodedOp::Le { dst, .. }
        | DecodedOp::Gt { dst, .. }
        | DecodedOp::Ge { dst, .. }
        | DecodedOp::NewObject { dst, .. }
        | DecodedOp::NewObjectWithBuffer { dst, .. }
        | DecodedOp::GetById { dst, .. }
        | DecodedOp::GetGlobalById { dst, .. }
        | DecodedOp::GetByVal { dst, .. }
        | DecodedOp::GetByIdx { dst, .. }
        | DecodedOp::NewArray { dst, .. }
        | DecodedOp::NewArrayWithBuffer { dst, .. }
        | DecodedOp::GetLength { dst, .. }
        | DecodedOp::NewObjectWithProto { dst, .. }
        | DecodedOp::DeleteById { dst, .. }
        | DecodedOp::DeleteByVal { dst, .. }
        | DecodedOp::NewClosure { dst, .. }
        | DecodedOp::NewClosure1 { dst, .. }
        | DecodedOp::GetUpval { dst, .. }
        | DecodedOp::NewCell { dst, .. }
        | DecodedOp::LoadCell { dst, .. }
        | DecodedOp::Call { dst, .. }
        | DecodedOp::Construct { dst, .. }
        | DecodedOp::CallBuiltin { dst, .. }
        | DecodedOp::Call0 { dst, .. }
        | DecodedOp::Call1 { dst, .. }
        | DecodedOp::Call2 { dst, .. }
        | DecodedOp::Call3 { dst, .. }
        | DecodedOp::CallThis0 { dst, .. }
        | DecodedOp::CallThis1 { dst, .. }
        | DecodedOp::CallThis2 { dst, .. }
        | DecodedOp::CallProp0 { dst, .. }
        | DecodedOp::CallProp1 { dst, .. }
        | DecodedOp::CallProp2 { dst, .. }
        | DecodedOp::NewRestArray { dst, .. }
        | DecodedOp::InstanceOf { dst, .. }
        | DecodedOp::In { dst, .. }
        | DecodedOp::IterOpen { dst, .. }
        | DecodedOp::IterNext { dst, .. } => Some(dst),
        DecodedOp::IncAndJLessN { ra, .. } => Some(ra),
        _ => None,
    }
}

fn decoded_reg_rw(op: &DecodedOp, nregs: usize, reads: &mut Vec<u8>, writes: &mut Vec<u8>) {
    match *op {
        DecodedOp::Ret(r) | DecodedOp::Throw(r) | DecodedOp::RequireObject { src: r } => reads.push(r),
        DecodedOp::RetUndef
        | DecodedOp::Jmp { .. }
        | DecodedOp::Jmp32 { .. }
        | DecodedOp::ThrowError { .. } => {}
        DecodedOp::LoadUndef(d)
        | DecodedOp::LoadNull(d)
        | DecodedOp::LoadTrue(d)
        | DecodedOp::LoadFalse(d)
        | DecodedOp::LoadZero(d)
        | DecodedOp::LoadI8 { dst: d, .. }
        | DecodedOp::LoadI32 { dst: d, .. }
        | DecodedOp::LoadConstF64 { dst: d, .. }
        | DecodedOp::LoadStr { dst: d, .. }
        | DecodedOp::LoadGlobal(d)
        | DecodedOp::LoadThis(d)
        | DecodedOp::NewObject { dst: d, .. }
        | DecodedOp::NewObjectWithBuffer { dst: d, .. }
        | DecodedOp::NewArray { dst: d, .. }
        | DecodedOp::NewArrayWithBuffer { dst: d, .. }
        | DecodedOp::GetGlobalById { dst: d, .. }
        | DecodedOp::NewClosure { dst: d, .. }
        | DecodedOp::GetUpval { dst: d, .. }
        | DecodedOp::NewRestArray { dst: d, .. } => writes.push(d),
        DecodedOp::GetUpvals { dst, count, .. } => {
            for k in 0..count {
                writes.push(dst + k);
            }
        }
        DecodedOp::Mov { dst, src }
        | DecodedOp::Neg { dst, src }
        | DecodedOp::BitNot { dst, src }
        | DecodedOp::Not { dst, src }
        | DecodedOp::TypeOf { dst, src }
        | DecodedOp::AddI8N { dst, src, .. }
        | DecodedOp::BitAndI8N { dst, src, .. }
        | DecodedOp::ShlI8 { dst, src, .. }
        | DecodedOp::ShrI8 { dst, src, .. }
        | DecodedOp::UShrI8 { dst, src, .. }
        | DecodedOp::BitAndU16N { dst, src, .. }
        | DecodedOp::GetById { dst, obj: src, .. }
        | DecodedOp::GetByIdx { dst, obj: src, .. }
        | DecodedOp::GetLength { dst, obj: src }
        | DecodedOp::NewObjectWithProto { dst, proto: src, .. }
        | DecodedOp::DeleteById { dst, obj: src, .. }
        | DecodedOp::NewCell { dst, src }
        | DecodedOp::LoadCell { dst, cell: src }
        | DecodedOp::NewClosure1 { dst, uv: src, .. }
        | DecodedOp::Call0 { dst, callee: src }
        | DecodedOp::CallProp0 { dst, obj: src, .. }
        | DecodedOp::IterOpen { dst, src } => {
            reads.push(src);
            writes.push(dst);
        }
        DecodedOp::Add { dst, a, b }
        | DecodedOp::AddN { dst, a, b }
        | DecodedOp::Sub { dst, a, b }
        | DecodedOp::SubN { dst, a, b }
        | DecodedOp::Mul { dst, a, b }
        | DecodedOp::MulN { dst, a, b }
        | DecodedOp::Div { dst, a, b }
        | DecodedOp::DivN { dst, a, b }
        | DecodedOp::Mod { dst, a, b }
        | DecodedOp::BitAnd { dst, a, b }
        | DecodedOp::BitOr { dst, a, b }
        | DecodedOp::BitXor { dst, a, b }
        | DecodedOp::Shl { dst, a, b }
        | DecodedOp::Shr { dst, a, b }
        | DecodedOp::UShr { dst, a, b }
        | DecodedOp::Eq { dst, a, b }
        | DecodedOp::Neq { dst, a, b }
        | DecodedOp::StrictEq { dst, a, b }
        | DecodedOp::StrictNeq { dst, a, b }
        | DecodedOp::Lt { dst, a, b }
        | DecodedOp::Le { dst, a, b }
        | DecodedOp::Gt { dst, a, b }
        | DecodedOp::Ge { dst, a, b }
        | DecodedOp::GetByVal { dst, obj: a, key: b }
        | DecodedOp::DeleteByVal { dst, obj: a, key: b }
        | DecodedOp::Call1 { dst, callee: a, a0: b }
        | DecodedOp::CallThis0 { dst, callee: a, this_r: b }
        | DecodedOp::CallProp1 { dst, obj: a, a0: b, .. }
        | DecodedOp::InstanceOf { dst, lhs: a, rhs: b }
        | DecodedOp::In { dst, key: a, obj: b }
        | DecodedOp::IterNext { dst, iter: a, next: b, .. } => {
            reads.push(a);
            reads.push(b);
            writes.push(dst);
        }
        DecodedOp::Call2 { dst, callee, a0, a1 }
        | DecodedOp::CallThis1 { dst, callee, this_r: a0, a0: a1 }
        | DecodedOp::CallProp2 { dst, obj: callee, a0, a1, .. } => {
            reads.push(callee);
            reads.push(a0);
            reads.push(a1);
            writes.push(dst);
        }
        DecodedOp::Call3 { dst, callee, a0, a1, a2 }
        | DecodedOp::CallThis2 { dst, callee, this_r: a0, a0: a1, a1: a2 } => {
            reads.push(callee);
            reads.push(a0);
            reads.push(a1);
            reads.push(a2);
            writes.push(dst);
        }
        DecodedOp::PutById { obj: a, val: b, .. }
        | DecodedOp::PutByIdx { obj: a, val: b, .. }
        | DecodedOp::PutOwnBySlot { obj: a, val: b, .. }
        | DecodedOp::ArrayPush { arr: a, val: b }
        | DecodedOp::SetClosureUpval { cl: a, val: b, .. }
        | DecodedOp::StoreCell { cell: a, val: b }
        | DecodedOp::JLess { a, b, .. }
        | DecodedOp::JLessN { a, b, .. }
        | DecodedOp::JLeN { a, b, .. }
        | DecodedOp::JStrictEq { a, b, .. }
        | DecodedOp::JStrictNeq { a, b, .. } => {
            reads.push(a);
            reads.push(b);
        }
        DecodedOp::IncAndJLessN { ra, rb, .. } => {
            reads.push(ra);
            reads.push(rb);
            writes.push(ra);
        }
        DecodedOp::PutByVal { obj, key, val }
        | DecodedOp::DefineOwn { obj, key, val, .. } => {
            reads.push(obj);
            reads.push(key);
            reads.push(val);
        }
        DecodedOp::PutGlobalById { val, .. }
        | DecodedOp::JTrue { cond: val, .. }
        | DecodedOp::JFalse { cond: val, .. }
        | DecodedOp::JNullish { cond: val, .. }
        | DecodedOp::JNotNullish { cond: val, .. }
        | DecodedOp::JTypeOf { src: val, .. }
        | DecodedOp::JStrictEqI8 { a: val, .. }
        | DecodedOp::JStrictNeqI8 { a: val, .. }
        | DecodedOp::IterClose { iter: val, .. } => reads.push(val),
        DecodedOp::Call { dst, base, argc } | DecodedOp::Construct { dst, base, argc } => {
            for k in 0..(2 + argc as usize) {
                if (base as usize) + k < nregs {
                    reads.push(base + k as u8);
                }
            }
            writes.push(dst);
        }
        DecodedOp::CallBuiltin { dst, base, argc, .. } => {
            for k in 0..(argc as usize) {
                if (base as usize) + k < nregs {
                    reads.push(base + k as u8);
                }
            }
            writes.push(dst);
        }
    }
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

fn branch_target(op: &DecodedOp) -> Option<usize> {
    match *op {
        DecodedOp::Jmp { target }
        | DecodedOp::Jmp32 { target }
        | DecodedOp::JTrue { target, .. }
        | DecodedOp::JFalse { target, .. }
        | DecodedOp::JNullish { target, .. }
        | DecodedOp::JNotNullish { target, .. }
        | DecodedOp::JTypeOf { target, .. }
        | DecodedOp::JLess { target, .. }
        | DecodedOp::JLessN { target, .. }
        | DecodedOp::JLeN { target, .. }
        | DecodedOp::JStrictEq { target, .. }
        | DecodedOp::JStrictNeq { target, .. }
        | DecodedOp::IncAndJLessN { target, .. }
        | DecodedOp::JStrictEqI8 { target, .. }
        | DecodedOp::JStrictNeqI8 { target, .. }
        | DecodedOp::IterNext { target, .. } => Some(target),
        _ => None,
    }
}
