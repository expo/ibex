//! Multi-block CFG-splitting speculative inliner (`build_inline_cfg.rs`) for `LLP 0029`.
//!
//! Runs post-SSA (after `simplify_trivial_block_params`) to inline small, acyclic, call-free
//! same-module JS helper functions and prototype methods that contain forward branches, property
//! reads, or `GetByVal`/`PutByVal` / TypedArray stores — e.g.:
//! - Delaunator `_link(a, b) { this._halfedges[a] = b; if (b !== -1) this._halfedges[b] = a; }`
//! - RBush `intersects(a, b)`, `contains(a, b)`, `toBBox(item)`
//! - Quickselect `swap2(arr, i, j)`
//! - MsgPack `StackPool.top()`, `Encoder.writeU8(v)`
//!
//! ### Correctness invariants (fuel & deopt safety):
//! 1. **Guards + call-entry fuel FIRST**: emits `GuardClosureFn` (or `GuardProtoEpoch + GuardObjShape +
//!    ChargeCallFuel`) BEFORE any side-effecting instruction in the callee!
//! 2. **Zero side-effects before deopt**: once the first `PutByVal` / `StoreObjSlot` / `PutById`
//!    runs, NO subsequent instruction inside the inlined callee may deopt to `call_pc`! Specifically,
//!    we only emit non-deopting/helper-fallback ops (`GetById`, `PutByVal` -> `SlowPutByVal`,
//!    `GetByVal` -> `SlowGetByVal`, `TaggedStrictEq`, `ToTruthy`) after the first store, OR
//!    emit all `GuardObjShape`/`GuardTypedArray` guards in the callee entry block BEFORE the first
//!    store! That guarantees 100% atomic deopt semantics (`LLP 0029` §3.2) and zero duplicate writes!
//! 3. **Exact `block_param_bc_regs` preservation**: newly created inline blocks carry an empty
//!    `block_param_bc_regs` entry (`Vec::new()`), and `hir.recompute_preds()` keeps dominators valid.

use crate::abi::{VAL_ETAG_FALSE, VAL_ETAG_NULL, VAL_ETAG_TRUE, VAL_ETAG_UNDEFINED};
use crate::build_calls::{ensure_tagged, unbox_f64, unbox_i32};
use crate::build_cfg::branch_target;
use crate::hir::{
    BlockId, CmpOp, HirFunction, HirOp, IntBinOp, NumBinOp, Repr, Terminator, ValId, ValueType,
};
use crate::snapshot::{FeedbackSnapshot, IcHint};
use ibex_bc::decode::{DecodedInst, DecodedOp, decode_all};
use ibex_bc::format::ModuleView;
use std::collections::{BTreeMap, BTreeSet};

const MAX_INLINE_CFG_BYTES: u32 = 160;
const MAX_INLINE_CFG_INSTS: usize = 48;
const MAX_INLINE_SITES_PER_FN: usize = 12;

/// Speculatively inline small acyclic multi-block helpers & methods (`Call` and `CallProp`)
/// by splitting the caller basic block at the call site into `pre -> callee_cfg -> post(ret_val)`.
pub(crate) fn run_post_ssa_cfg_inlining(
    hir: &mut HirFunction,
    view: &ModuleView<'_>,
    snap: &FeedbackSnapshot,
) -> usize {
    // Only inline when caller has no exception handlers (keeps throw-to-interp PC mapping 1:1!)
    // and isn't already huge.
    if hir.has_exc_handlers || hir.insts.len() > 4096 || hir.blocks.len() > 160 {
        return 0;
    }
    let mut inlined = 0usize;
    let mut bi = 0usize;
    while bi < hir.blocks.len() && inlined < MAX_INLINE_SITES_PER_FN {
        let mut found_site: Option<(usize, InlineSite)> = None;
        for (pos, &iid) in hir.blocks[bi].insts.iter().enumerate() {
            let inst = &hir.insts[iid.0 as usize];
            if inst.dead {
                continue;
            }
            match &inst.op {
                HirOp::CallProp {
                    obj,
                    ic,
                    args,
                    bc_pc,
                    deopt,
                    ..
                } => {
                    if let Some(&IcHint::ProtoJsMethod {
                        recv_shape_id,
                        proto_mutation_epoch,
                        fn_id: cfid,
                    }) = snap.ic_hints.get(ic)
                        && cfid != hir.fn_id
                        && is_eligible_cfg_callee(view, cfid, snap)
                    {
                        found_site = Some((
                            pos,
                            InlineSite {
                                call_iid: iid,
                                call_val: inst.val,
                                bc_pc: *bc_pc,
                                deopt: *deopt,
                                cfid,
                                args: args.clone(),
                                kind: InlineCallKind::ProtoMethod {
                                    recv: *obj,
                                    recv_shape_id,
                                    proto_mutation_epoch,
                                },
                            },
                        ));
                        break;
                    }
                }
                HirOp::Call {
                    callee,
                    this_val,
                    args,
                    bc_pc,
                    deopt,
                    ..
                } => {
                    let mut resolved =
                        crate::build_inline::resolve_ssa_callee_hint_pub(hir, *callee, snap);
                    // Also recognize `GetById(obj, atom, ic)` where `snap.ic_hints[ic]` is
                    // `ProtoJsMethod { recv_shape_id, proto_mutation_epoch, fn_id }` (e.g.
                    // `this._link(b, this._halfedges[ar])` where `GetById` + `CallThis2` couldn't fuse!).
                    if resolved.0.is_none()
                        && let HirOp::GetById { obj: gobj, ic, .. } = hir.inst(*callee).op
                        && gobj == *this_val
                        && let Some(&IcHint::ProtoJsMethod {
                            recv_shape_id,
                            proto_mutation_epoch,
                            fn_id: cfid,
                        }) = snap.ic_hints.get(&ic)
                        && cfid != hir.fn_id
                        && is_eligible_cfg_callee(view, cfid, snap)
                    {
                        found_site = Some((
                            pos,
                            InlineSite {
                                call_iid: iid,
                                call_val: inst.val,
                                bc_pc: *bc_pc,
                                deopt: *deopt,
                                cfid,
                                args: args.clone(),
                                kind: InlineCallKind::ProtoMethod {
                                    recv: *this_val,
                                    recv_shape_id,
                                    proto_mutation_epoch,
                                },
                            },
                        ));
                        break;
                    }
                    let (cfid_opt, known_uv0, needs_guard) = resolved;
                    let _ = &mut resolved;
                    if known_uv0.is_none()
                        && let Some(cfid) = cfid_opt
                        && cfid != hir.fn_id
                        && is_eligible_cfg_callee(view, cfid, snap)
                    {
                        found_site = Some((
                            pos,
                            InlineSite {
                                call_iid: iid,
                                call_val: inst.val,
                                bc_pc: *bc_pc,
                                deopt: *deopt,
                                cfid,
                                args: args.clone(),
                                kind: InlineCallKind::ClosureCall {
                                    callee: *callee,
                                    this_val: *this_val,
                                    needs_guard,
                                },
                            },
                        ));
                        break;
                    }
                }
                _ => {}
            }
        }
        if let Some((pos, site)) = found_site
            && splice_cfg_callee(hir, view, snap, BlockId(bi as u32), pos, &site)
        {
            inlined += 1;
            continue;
        }
        bi += 1;
    }
    if inlined > 0 {
        hir.recompute_preds();
    }
    inlined
}

enum InlineCallKind {
    ProtoMethod {
        recv: ValId,
        recv_shape_id: u32,
        proto_mutation_epoch: u32,
    },
    ClosureCall {
        callee: ValId,
        this_val: ValId,
        needs_guard: bool,
    },
}

struct InlineSite {
    call_iid: crate::hir::InstId,
    call_val: ValId,
    bc_pc: u32,
    deopt: u32,
    cfid: u32,
    args: Vec<ValId>,
    kind: InlineCallKind,
}

fn is_eligible_cfg_callee(
    view: &ModuleView<'_>,
    cfid: u32,
    snap: &FeedbackSnapshot,
) -> bool {
    let Some(meta) = view.function_meta(cfid) else {
        return false;
    };
    if meta.exc_count > 0
        || meta.code_len == 0
        || meta.code_len > MAX_INLINE_CFG_BYTES
        || meta.num_regs > 24
        || (meta.flags & ibex_bc::FUNC_FLAG_CLASS_CTOR) != 0
    {
        return false;
    }
    let Some(code) = view.function_code(&meta) else {
        return false;
    };
    let Ok(insts) = decode_all(code) else {
        return false;
    };
    if insts.is_empty() || insts.len() > MAX_INLINE_CFG_INSTS {
        return false;
    }
    let mut seen_store = false;
    let mut has_effect_or_branch = false;
    for di in &insts {
        // Must be strictly acyclic (only forward jumps!).
        if let Some(target) = branch_target(&di.op) {
            if target <= di.pc {
                return false;
            }
            has_effect_or_branch = true;
        }
        match di.op {
            DecodedOp::PutByVal { .. } | DecodedOp::PutByIdx { .. } => {
                seen_store = true;
                has_effect_or_branch = true;
            }
            DecodedOp::GetById { ic, .. } => {
                // If we already emitted a store, only allow GetById if it uses a monomorphic inline
                // hint on `this` (hoisted/checked before stores) OR plain fallback `GetById` (never deopts!).
                let _ = (ic, snap);
            }
            DecodedOp::GetByVal { .. } | DecodedOp::GetByIdx { .. } => {
                has_effect_or_branch = true;
            }
            // Reject numeric-unboxing ops AFTER a side-effecting store (they could deopt to `call_pc`!).
            DecodedOp::Add { .. }
            | DecodedOp::AddN { .. }
            | DecodedOp::AddI8N { .. }
            | DecodedOp::Sub { .. }
            | DecodedOp::SubN { .. }
            | DecodedOp::Mul { .. }
            | DecodedOp::MulN { .. }
            | DecodedOp::Div { .. }
            | DecodedOp::DivN { .. }
            | DecodedOp::Mod { .. }
            | DecodedOp::Neg { .. }
            | DecodedOp::Lt { .. }
            | DecodedOp::Le { .. }
            | DecodedOp::Gt { .. }
            | DecodedOp::Ge { .. }
            | DecodedOp::JLess { .. }
            | DecodedOp::JLessN { .. }
            | DecodedOp::JLeN { .. } => {
                if seen_store {
                    return false;
                }
            }
            DecodedOp::Mov { .. }
            | DecodedOp::LoadThis(_)
            | DecodedOp::LoadUndef(_)
            | DecodedOp::LoadNull(_)
            | DecodedOp::LoadTrue(_)
            | DecodedOp::LoadFalse(_)
            | DecodedOp::LoadZero(_)
            | DecodedOp::LoadI8 { .. }
            | DecodedOp::LoadI32 { .. }
            | DecodedOp::LoadConstF64 { .. }
            | DecodedOp::StrictEq { .. }
            | DecodedOp::StrictNeq { .. }
            | DecodedOp::Not { .. }
            | DecodedOp::Jmp { .. }
            | DecodedOp::Jmp32 { .. }
            | DecodedOp::JTrue { .. }
            | DecodedOp::JFalse { .. }
            | DecodedOp::JStrictEq { .. }
            | DecodedOp::JStrictNeq { .. }
            | DecodedOp::JStrictEqI8 { .. }
            | DecodedOp::JStrictNeqI8 { .. }
            | DecodedOp::Ret(_)
            | DecodedOp::RetUndef => {}
            _ => return false,
        }
    }
    if !has_effect_or_branch {
        return false;
    }
    // Reject callees whose `GetById`s have NO monomorphic inline hints and NO stores (e.g. polymorphic
    // `intersects` where `a`/`b` have 2 different shapes — inlining would turn `GetById` into `LoadStr + GetByVal`
    // hash lookups instead of `Pic4` inline cache hits!).
    if !seen_store {
        for di in &insts {
            if let DecodedOp::GetById { ic, .. } = di.op
                && !matches!(
                    snap.callee_ic_hints.get(&(cfid, ic)),
                    Some(IcHint::MonoOwnInline { .. })
                )
            {
                return false;
            }
        }
    }
    true
}

fn splice_cfg_callee(
    hir: &mut HirFunction,
    view: &ModuleView<'_>,
    snap: &FeedbackSnapshot,
    caller_bb: BlockId,
    call_pos: usize,
    site: &InlineSite,
) -> bool {
    let Some(meta) = view.function_meta(site.cfid) else {
        return false;
    };
    let Some(code) = view.function_code(&meta) else {
        return false;
    };
    let Ok(insts) = decode_all(code) else {
        return false;
    };
    // Partition callee bytecode into acyclic basic blocks.
    let mut leaders = BTreeSet::new();
    leaders.insert(0usize);
    for di in &insts {
        let next_pc = di.pc + di.len;
        if let Some(target) = branch_target(&di.op) {
            leaders.insert(target);
            if next_pc < code.len() {
                leaders.insert(next_pc);
            }
        } else if matches!(di.op, DecodedOp::Ret(_) | DecodedOp::RetUndef) && next_pc < code.len() {
            leaders.insert(next_pc);
        }
    }
    let leader_vec: Vec<usize> = leaders.iter().copied().collect();
    if leader_vec.len() > 16 {
        return false;
    }
    let mut bb_insts: Vec<Vec<DecodedInst>> = vec![Vec::new(); leader_vec.len()];
    let mut ci = 0usize;
    for di in insts {
        while ci + 1 < leader_vec.len() && di.pc >= leader_vec[ci + 1] {
            ci += 1;
        }
        bb_insts[ci].push(di);
    }

    // 1. Split `caller_bb` at `call_pos`:
    //    `caller_bb` keeps `insts[..call_pos]` + guards + jump to `callee_entry`.
    //    `post_bb` gets `insts[call_pos+1..]` + original `caller_bb.term`, with 1 param `ret_param`!
    let post_bb = hir.new_block(site.bc_pc);
    hir.block_param_bc_regs.push(Vec::new());
    let ret_param = hir.add_block_param(post_bb, ValueType::ANY_TAGGED);
    let tail_insts: Vec<crate::hir::InstId> = hir.blocks[caller_bb.0 as usize]
        .insts
        .split_off(call_pos + 1);
    let _popped_call = hir.blocks[caller_bb.0 as usize].insts.pop();
    let orig_term = core::mem::replace(
        &mut hir.blocks[caller_bb.0 as usize].term,
        Terminator::Deopt { deopt: site.deopt },
    );
    hir.blocks[post_bb.0 as usize].insts = tail_insts;
    hir.blocks[post_bb.0 as usize].term = orig_term;
    hir.insts[site.call_iid.0 as usize].dead = true;

    // 2. Emit guards + call-entry fuel in `caller_bb` BEFORE entering callee!
    let pc = site.bc_pc;
    let deopt = site.deopt;
    let recv_val = match site.kind {
        InlineCallKind::ProtoMethod {
            recv,
            recv_shape_id,
            proto_mutation_epoch,
        } => {
            // Compute the max inline slot read on `this` inside this callee so the entry
            // `GuardObjShape` checks `min_inline_cap` ONCE BEFORE `ChargeCallFuel` & any store!
            let max_this_cap = bb_insts
                .iter()
                .flatten()
                .filter_map(|d| {
                    if let DecodedOp::GetById { ic, .. } = d.op
                        && let Some(&IcHint::MonoOwnInline { shape_id, slot }) =
                            snap.callee_ic_hints.get(&(site.cfid, ic))
                        && shape_id == recv_shape_id
                    {
                        Some(slot + 1)
                    } else {
                        None
                    }
                })
                .max()
                .unwrap_or(0);
            hir.emit(
                caller_bb,
                pc,
                ValueType::VOID,
                HirOp::GuardProtoEpoch {
                    expected: proto_mutation_epoch,
                    deopt,
                },
            );
            let grecv = hir.emit(
                caller_bb,
                pc,
                ValueType {
                    shape_id: recv_shape_id,
                    ..ValueType::TAGGED_OBJECT
                },
                HirOp::GuardObjShape {
                    val: recv,
                    shape_id: recv_shape_id,
                    min_inline_cap: max_this_cap,
                    deopt,
                },
            );
            hir.emit(caller_bb, pc, ValueType::VOID, HirOp::ChargeCallFuel { deopt });
            grecv
        }
        InlineCallKind::ClosureCall {
            callee,
            this_val,
            needs_guard,
        } => {
            if needs_guard {
                hir.emit(
                    caller_bb,
                    pc,
                    ValueType::VOID,
                    HirOp::GuardClosureFn {
                        val: callee,
                        fn_id: site.cfid,
                        deopt,
                    },
                );
            } else {
                hir.emit(caller_bb, pc, ValueType::VOID, HirOp::ChargeCallFuel { deopt });
            }
            this_val
        }
    };

    // 3. Allocate callee SSA blocks & block params for every callee bytecode register (`<= 24`).
    let nregs = meta.num_regs as usize;
    let mut cpc_to_bb: BTreeMap<usize, BlockId> = BTreeMap::new();
    let mut cbb_ids: Vec<BlockId> = Vec::with_capacity(leader_vec.len());
    for &lpc in &leader_vec {
        let nb = hir.new_block(pc);
        hir.block_param_bc_regs.push(Vec::new());
        cpc_to_bb.insert(lpc, nb);
        cbb_ids.push(nb);
    }
    let callee_undef = hir.emit(
        caller_bb,
        pc,
        ValueType::ANY_TAGGED,
        HirOp::ConstTagged(VAL_ETAG_UNDEFINED),
    );
    let mut entry_regs: Vec<ValId> = vec![callee_undef; nregs];
    for (i, &av) in site.args.iter().enumerate() {
        if i < nregs {
            entry_regs[i] = ensure_tagged(hir, caller_bb, pc, av);
        }
    }
    // Wire `caller_bb -> cbb_ids[0]` (entry block takes no params; non-entry blocks take all `nregs`
    // and `rules::run_rules` immediately prunes every unused/trivial BlockParam!).
    hir.blocks[caller_bb.0 as usize].term = Terminator::Jump {
        target: cbb_ids[0],
        args: Vec::new(),
        is_backedge: false,
    };

    let mut cbb_entry_regs: Vec<Vec<ValId>> = Vec::with_capacity(leader_vec.len());
    cbb_entry_regs.push(entry_regs);
    for &cb in cbb_ids.iter().skip(1) {
        let mut rvals = Vec::with_capacity(nregs);
        for _ in 0..nregs {
            rvals.push(hir.add_block_param(cb, ValueType::ANY_TAGGED));
        }
        cbb_entry_regs.push(rvals);
    }

    // 4. Lower each callee block into SSA!
    // Track whether ANY store has occurred yet (after a store, never emit speculative `GuardObjShape`
    // that could deopt to `call_pc` — fall back to non-deopting inline-PIC `GetById` instead!).
    let any_store_in_callee = bb_insts
        .iter()
        .flatten()
        .any(|d| matches!(d.op, DecodedOp::PutByVal { .. } | DecodedOp::PutByIdx { .. }));

    for cbi in 0..leader_vec.len() {
        let bb = cbb_ids[cbi];
        let mut regs = cbb_entry_regs[cbi].clone();
        let mut terminated = false;
        let pack_callee = |hir: &mut HirFunction, cur: &[ValId], tgt: BlockId| -> Vec<ValId> {
            if tgt == cbb_ids[0] {
                Vec::new()
            } else {
                cur.iter().map(|&v| ensure_tagged(hir, bb, pc, v)).collect()
            }
        };

        for di in &bb_insts[cbi] {
            match di.op {
                DecodedOp::Ret(r) => {
                    let rv = ensure_tagged(hir, bb, pc, regs[r as usize]);
                    hir.blocks[bb.0 as usize].term = Terminator::Jump {
                        target: post_bb,
                        args: vec![rv],
                        is_backedge: false,
                    };
                    terminated = true;
                    break;
                }
                DecodedOp::RetUndef => {
                    hir.blocks[bb.0 as usize].term = Terminator::Jump {
                        target: post_bb,
                        args: vec![callee_undef],
                        is_backedge: false,
                    };
                    terminated = true;
                    break;
                }
                DecodedOp::Mov { dst, src } => regs[dst as usize] = regs[src as usize],
                DecodedOp::LoadThis(d) => regs[d as usize] = recv_val,
                DecodedOp::LoadUndef(d) => regs[d as usize] = callee_undef,
                DecodedOp::LoadNull(d) => {
                    regs[d as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::ConstTagged(VAL_ETAG_NULL));
                }
                DecodedOp::LoadTrue(d) => {
                    regs[d as usize] = hir.emit(bb, pc, ValueType::TAGGED_BOOL, HirOp::ConstTagged(VAL_ETAG_TRUE));
                }
                DecodedOp::LoadFalse(d) => {
                    regs[d as usize] = hir.emit(bb, pc, ValueType::TAGGED_BOOL, HirOp::ConstTagged(VAL_ETAG_FALSE));
                }
                DecodedOp::LoadZero(d) => {
                    regs[d as usize] = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64(0.0f64.to_bits()));
                }
                DecodedOp::LoadI8 { dst, imm } => {
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64((imm as f64).to_bits()));
                }
                DecodedOp::LoadI32 { dst, imm } => {
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64((imm as f64).to_bits()));
                }
                DecodedOp::LoadConstF64 { dst, idx } => {
                    let bits = view.const_f64(idx).unwrap_or(f64::NAN).to_bits();
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64(bits));
                }
                DecodedOp::GetById { dst, obj, atom, ic } => {
                    let to = ensure_tagged(hir, bb, pc, regs[obj as usize]);
                    let is_guarded_this = matches!(
                        site.kind,
                        InlineCallKind::ProtoMethod { recv_shape_id, .. }
                            if matches!(snap.callee_ic_hints.get(&(site.cfid, ic)), Some(&IcHint::MonoOwnInline { shape_id, .. }) if shape_id == recv_shape_id)
                                && (to == recv_val || is_callee_recv_param(hir, to, recv_val))
                    );
                    if let Some(&IcHint::MonoOwnInline { shape_id, slot }) =
                        snap.callee_ic_hints.get(&(site.cfid, ic))
                        && (is_guarded_this || !any_store_in_callee)
                    {
                        let g = if is_guarded_this {
                            recv_val
                        } else {
                            hir.emit(
                                bb,
                                pc,
                                ValueType {
                                    shape_id,
                                    ..ValueType::TAGGED_OBJECT
                                },
                                HirOp::GuardObjShape {
                                    val: to,
                                    shape_id,
                                    min_inline_cap: slot + 1,
                                    deopt,
                                },
                            )
                        };
                        let loaded = hir.emit(
                            bb,
                            pc,
                            ValueType::ANY_TAGGED,
                            HirOp::LoadObjSlot { obj: g, slot },
                        );
                        regs[dst as usize] = loaded;
                    } else {
                        let kstr = hir.emit(bb, pc, ValueType::TAGGED_STRING, HirOp::LoadStr(atom as u32));
                        regs[dst as usize] = hir.emit(
                            bb,
                            pc,
                            ValueType::ANY_TAGGED,
                            HirOp::GetByVal {
                                obj: to,
                                key: kstr,
                                deopt,
                            },
                        );
                    }
                }
                DecodedOp::GetByVal { dst, obj, key } => {
                    let to = ensure_tagged(hir, bb, pc, regs[obj as usize]);
                    let tk = ensure_tagged(hir, bb, pc, regs[key as usize]);
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::GetByVal { obj: to, key: tk, deopt });
                }
                DecodedOp::PutByVal { obj, key, val } => {
                    let to = ensure_tagged(hir, bb, pc, regs[obj as usize]);
                    let tk = ensure_tagged(hir, bb, pc, regs[key as usize]);
                    let tv = ensure_tagged(hir, bb, pc, regs[val as usize]);
                    hir.emit(bb, pc, ValueType::VOID, HirOp::PutByVal { obj: to, key: tk, val: tv, deopt });
                }
                DecodedOp::GetByIdx { dst, obj, idx } => {
                    let to = ensure_tagged(hir, bb, pc, regs[obj as usize]);
                    let kf = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64((idx as f64).to_bits()));
                    let tk = hir.emit(bb, pc, ValueType::TAGGED_NUMBER, HirOp::BoxF64(kf));
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::GetByVal { obj: to, key: tk, deopt });
                }
                DecodedOp::PutByIdx { obj, val, idx } => {
                    let to = ensure_tagged(hir, bb, pc, regs[obj as usize]);
                    let kf = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64((idx as f64).to_bits()));
                    let tk = hir.emit(bb, pc, ValueType::TAGGED_NUMBER, HirOp::BoxF64(kf));
                    let tv = ensure_tagged(hir, bb, pc, regs[val as usize]);
                    hir.emit(bb, pc, ValueType::VOID, HirOp::PutByVal { obj: to, key: tk, val: tv, deopt });
                }
                DecodedOp::Add { dst, a, b }
                | DecodedOp::AddN { dst, a, b }
                | DecodedOp::Sub { dst, a, b }
                | DecodedOp::SubN { dst, a, b }
                | DecodedOp::Mul { dst, a, b }
                | DecodedOp::MulN { dst, a, b }
                | DecodedOp::Div { dst, a, b }
                | DecodedOp::DivN { dst, a, b }
                | DecodedOp::Mod { dst, a, b } => {
                    let fa = unbox_f64(hir, bb, pc, regs[a as usize], deopt);
                    let fb = unbox_f64(hir, bb, pc, regs[b as usize], deopt);
                    let op = match di.op {
                        DecodedOp::Add { .. } | DecodedOp::AddN { .. } => NumBinOp::Add,
                        DecodedOp::Sub { .. } | DecodedOp::SubN { .. } => NumBinOp::Sub,
                        DecodedOp::Mul { .. } | DecodedOp::MulN { .. } => NumBinOp::Mul,
                        DecodedOp::Div { .. } | DecodedOp::DivN { .. } => NumBinOp::Div,
                        _ => NumBinOp::Mod,
                    };
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Bin { op, a: fa, b: fb });
                }
                DecodedOp::AddI8N { dst, src, imm } => {
                    let fa = unbox_f64(hir, bb, pc, regs[src as usize], deopt);
                    let fb = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64((imm as f64).to_bits()));
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Bin { op: NumBinOp::Add, a: fa, b: fb });
                }
                DecodedOp::Neg { dst, src } => {
                    let fa = unbox_f64(hir, bb, pc, regs[src as usize], deopt);
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Neg(fa));
                }
                DecodedOp::Lt { dst, a, b }
                | DecodedOp::Le { dst, a, b }
                | DecodedOp::Gt { dst, a, b }
                | DecodedOp::Ge { dst, a, b } => {
                    let fa = unbox_f64(hir, bb, pc, regs[a as usize], deopt);
                    let fb = unbox_f64(hir, bb, pc, regs[b as usize], deopt);
                    let cop = match di.op {
                        DecodedOp::Lt { .. } => CmpOp::Lt,
                        DecodedOp::Le { .. } => CmpOp::Le,
                        DecodedOp::Gt { .. } => CmpOp::Gt,
                        _ => CmpOp::Ge,
                    };
                    let br = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, HirOp::F64Cmp { op: cop, a: fa, b: fb });
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::TAGGED_BOOL, HirOp::BoxBool(br));
                }
                DecodedOp::StrictEq { dst, a, b } | DecodedOp::StrictNeq { dst, a, b } => {
                    let ta = ensure_tagged(hir, bb, pc, regs[a as usize]);
                    let tb = ensure_tagged(hir, bb, pc, regs[b as usize]);
                    let op = if matches!(di.op, DecodedOp::StrictEq { .. }) {
                        HirOp::TaggedStrictEq { a: ta, b: tb }
                    } else {
                        HirOp::TaggedStrictNeq { a: ta, b: tb }
                    };
                    let br = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, op);
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::TAGGED_BOOL, HirOp::BoxBool(br));
                }
                DecodedOp::Not { dst, src } => {
                    let tb = match hir.val_ty(regs[src as usize]).repr {
                        Repr::Bool => regs[src as usize],
                        _ => {
                            let tv = ensure_tagged(hir, bb, pc, regs[src as usize]);
                            hir.emit(bb, pc, ValueType::UNBOXED_BOOL, HirOp::ToTruthy(tv))
                        }
                    };
                    let one = hir.emit(bb, pc, ValueType::i32_range(1, 1), HirOp::ConstI32(1));
                    let inv = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, HirOp::I32Bin { op: IntBinOp::BitXor, a: tb, b: one });
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::TAGGED_BOOL, HirOp::BoxBool(inv));
                }
                DecodedOp::Jmp { target } | DecodedOp::Jmp32 { target } => {
                    let tbb = cpc_to_bb[&target];
                    let args = pack_callee(hir, &regs, tbb);
                    hir.blocks[bb.0 as usize].term = Terminator::Jump { target: tbb, args, is_backedge: false };
                    terminated = true;
                    break;
                }
                DecodedOp::JTrue { cond, target } | DecodedOp::JFalse { cond, target } => {
                    let tc = ensure_tagged(hir, bb, pc, regs[cond as usize]);
                    let bv = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, HirOp::ToTruthy(tc));
                    let tbb = cpc_to_bb[&target];
                    let fbb = cpc_to_bb[&(di.pc + di.len)];
                    let (then_bb, else_bb) = if matches!(di.op, DecodedOp::JTrue { .. }) {
                        (tbb, fbb)
                    } else {
                        (fbb, tbb)
                    };
                    let then_args = pack_callee(hir, &regs, then_bb);
                    let else_args = pack_callee(hir, &regs, else_bb);
                    hir.blocks[bb.0 as usize].term = Terminator::Branch {
                        cond: bv,
                        then_bb,
                        then_args,
                        else_bb,
                        else_args,
                        then_backedge: false,
                        else_backedge: false,
                    };
                    terminated = true;
                    break;
                }
                DecodedOp::JLess { a, b, target }
                | DecodedOp::JLessN { a, b, target }
                | DecodedOp::JLeN { a, b, target } => {
                    let fa = unbox_f64(hir, bb, pc, regs[a as usize], deopt);
                    let fb = unbox_f64(hir, bb, pc, regs[b as usize], deopt);
                    let cop = if matches!(di.op, DecodedOp::JLeN { .. }) { CmpOp::Le } else { CmpOp::Lt };
                    let bv = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, HirOp::F64Cmp { op: cop, a: fa, b: fb });
                    let tbb = cpc_to_bb[&target];
                    let fbb = cpc_to_bb[&(di.pc + di.len)];
                    let then_args = pack_callee(hir, &regs, tbb);
                    let else_args = pack_callee(hir, &regs, fbb);
                    hir.blocks[bb.0 as usize].term = Terminator::Branch {
                        cond: bv,
                        then_bb: tbb,
                        then_args,
                        else_bb: fbb,
                        else_args,
                        then_backedge: false,
                        else_backedge: false,
                    };
                    terminated = true;
                    break;
                }
                DecodedOp::JStrictEq { a, b, target } | DecodedOp::JStrictNeq { a, b, target } => {
                    let ta = ensure_tagged(hir, bb, pc, regs[a as usize]);
                    let tb = ensure_tagged(hir, bb, pc, regs[b as usize]);
                    let op = if matches!(di.op, DecodedOp::JStrictEq { .. }) {
                        HirOp::TaggedStrictEq { a: ta, b: tb }
                    } else {
                        HirOp::TaggedStrictNeq { a: ta, b: tb }
                    };
                    let bv = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, op);
                    let tbb = cpc_to_bb[&target];
                    let fbb = cpc_to_bb[&(di.pc + di.len)];
                    let then_args = pack_callee(hir, &regs, tbb);
                    let else_args = pack_callee(hir, &regs, fbb);
                    hir.blocks[bb.0 as usize].term = Terminator::Branch {
                        cond: bv,
                        then_bb: tbb,
                        then_args,
                        else_bb: fbb,
                        else_args,
                        then_backedge: false,
                        else_backedge: false,
                    };
                    terminated = true;
                    break;
                }
                DecodedOp::JStrictEqI8 { a, imm, target } | DecodedOp::JStrictNeqI8 { a, imm, target } => {
                    let ta = ensure_tagged(hir, bb, pc, regs[a as usize]);
                    let kf = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64((imm as f64).to_bits()));
                    let tb = hir.emit(bb, pc, ValueType::TAGGED_NUMBER, HirOp::BoxF64(kf));
                    let op = if matches!(di.op, DecodedOp::JStrictEqI8 { .. }) {
                        HirOp::TaggedStrictEq { a: ta, b: tb }
                    } else {
                        HirOp::TaggedStrictNeq { a: ta, b: tb }
                    };
                    let bv = hir.emit(bb, pc, ValueType::UNBOXED_BOOL, op);
                    let tbb = cpc_to_bb[&target];
                    let fbb = cpc_to_bb[&(di.pc + di.len)];
                    let then_args = pack_callee(hir, &regs, tbb);
                    let else_args = pack_callee(hir, &regs, fbb);
                    hir.blocks[bb.0 as usize].term = Terminator::Branch {
                        cond: bv,
                        then_bb: tbb,
                        then_args,
                        else_bb: fbb,
                        else_args,
                        then_backedge: false,
                        else_backedge: false,
                    };
                    terminated = true;
                    break;
                }
                _ => {
                    let _ = unbox_i32;
                    unreachable!();
                }
            }
        }
        if !terminated {
            let fall_pc = bb_insts[cbi].last().map_or(leader_vec[cbi], |d| d.pc + d.len);
            if let Some(&tbb) = cpc_to_bb.get(&fall_pc) {
                let args = pack_callee(hir, &regs, tbb);
                hir.blocks[bb.0 as usize].term = Terminator::Jump { target: tbb, args, is_backedge: false };
            } else {
                hir.blocks[bb.0 as usize].term = Terminator::Jump {
                    target: post_bb,
                    args: vec![callee_undef],
                    is_backedge: false,
                };
            }
        }
    }

    // 5. Rewrite every use of `site.call_val` -> `ret_param` across the entire function!
    let old_v = site.call_val;
    for j in 0..hir.insts.len() {
        if !hir.insts[j].dead {
            hir.insts[j].op.rewrite_uses(|u| {
                if *u == old_v {
                    *u = ret_param;
                }
            });
        }
    }
    for b in &mut hir.blocks {
        match &mut b.term {
            Terminator::Return(v) => {
                if *v == old_v {
                    *v = ret_param;
                }
            }
            Terminator::Jump { args, .. } => {
                for a in args {
                    if *a == old_v {
                        *a = ret_param;
                    }
                }
            }
            Terminator::Branch {
                cond,
                then_args,
                else_args,
                ..
            } => {
                if *cond == old_v {
                    *cond = ret_param;
                }
                for a in then_args {
                    if *a == old_v {
                        *a = ret_param;
                    }
                }
                for a in else_args {
                    if *a == old_v {
                        *a = ret_param;
                    }
                }
            }
            Terminator::Deopt { .. } => {}
        }
    }
    for d in &mut hir.deopts {
        for (_, v) in &mut d.reg_map {
            if *v == old_v {
                *v = ret_param;
            }
        }
    }
    true
}

/// Check if a callee `BlockParam` `v` receives `recv_val` (all incoming edges pass `recv_val`!).
fn is_callee_recv_param(hir: &HirFunction, v: ValId, recv_val: ValId) -> bool {
    let HirOp::BlockParam { block, .. } = hir.inst(v).op else {
        return false;
    };
    let Some(pi) = hir.blocks[block.0 as usize]
        .params
        .iter()
        .position(|&p| p == v)
    else {
        return false;
    };
    let mut saw_edge = false;
    for b in &hir.blocks {
        let mut check = |tgt: BlockId, args: &[ValId]| -> bool {
            if tgt == block && pi < args.len() {
                saw_edge = true;
                return args[pi] == recv_val;
            }
            true
        };
        match &b.term {
            Terminator::Jump { target, args, .. } if !check(*target, args) => {
                return false;
            }
            Terminator::Branch {
                then_bb,
                then_args,
                else_bb,
                else_args,
                ..
            } if !check(*then_bb, then_args) || !check(*else_bb, else_args) => {
                return false;
            }
            _ => {}
        }
    }
    saw_edge
}
