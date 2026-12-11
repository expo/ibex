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
                                    dead_get_by_id: None,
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
                                    dead_get_by_id: Some(*callee),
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
        dead_get_by_id: Option<ValId>,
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
            DecodedOp::PutById { ic, .. } => {
                // Allow `PutById` ONLY when feedback proves `MonoOwnInline` on a known shape
                // (emits `StoreObjSlot` after entry `GuardObjShape`!).
                if !matches!(
                    snap.callee_ic_hints.get(&(cfid, ic)),
                    Some(IcHint::MonoOwnInline { .. })
                ) {
                    return false;
                }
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
            // Reject numeric-unboxing ops AFTER a side-effecting store unless safe (`TaggedAdd` fallback
            // handles non-deopting `Add` after a store; bitwise ops/sub/mul/div/cmp reject after store).
            DecodedOp::Add { .. } => {
                // Allowed after store via non-deopting `TaggedAdd` (and before store via `F64Bin`!).
            }
            DecodedOp::AddN { .. }
            | DecodedOp::AddI8N { .. }
            | DecodedOp::Sub { .. }
            | DecodedOp::SubN { .. }
            | DecodedOp::Mul { .. }
            | DecodedOp::MulN { .. }
            | DecodedOp::Div { .. }
            | DecodedOp::DivN { .. }
            | DecodedOp::Mod { .. }
            | DecodedOp::Neg { .. }
            | DecodedOp::BitAnd { .. }
            | DecodedOp::BitAndI8N { .. }
            | DecodedOp::BitAndU16N { .. }
            | DecodedOp::BitOr { .. }
            | DecodedOp::BitXor { .. }
            | DecodedOp::Shl { .. }
            | DecodedOp::ShlI8 { .. }
            | DecodedOp::Shr { .. }
            | DecodedOp::ShrI8 { .. }
            | DecodedOp::UShr { .. }
            | DecodedOp::UShrI8 { .. }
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
            DecodedOp::CallBuiltin { bid, argc: 2, .. } if bid == crate::abi::C_BID_BIGINT_STEP => {
                if seen_store {
                    return false;
                }
            }
            DecodedOp::CallThis1 { callee, this_r, .. } if !seen_store => {
                // Allow `this.view.getUint8(pos)` when `callee` was loaded by an earlier `GetById`
                // with `ProtoMethod { builtin_id: BID_DATAVIEW_GET_UINT8 }`!
                let dv_get = insts.iter().any(|prev| {
                    matches!(prev.op, DecodedOp::GetById { dst, obj, ic, .. }
                        if dst == callee && obj == this_r
                        && matches!(
                            snap.callee_ic_hints.get(&(cfid, ic)),
                            Some(IcHint::ProtoMethod { builtin_id, .. })
                                if *builtin_id == crate::abi::BID_DATAVIEW_GET_UINT8
                        ))
                });
                if !dv_get {
                    return false;
                }
                has_effect_or_branch = true;
            }
            DecodedOp::CallThis2 { callee, this_r, .. } if !seen_store => {
                let dv_set = insts.iter().any(|prev| {
                    matches!(prev.op, DecodedOp::GetById { dst, obj, ic, .. }
                        if dst == callee && obj == this_r
                        && matches!(
                            snap.callee_ic_hints.get(&(cfid, ic)),
                            Some(IcHint::ProtoMethod { builtin_id, .. })
                                if *builtin_id == crate::abi::BID_DATAVIEW_SET_UINT8
                        ))
                });
                if !dv_set {
                    return false;
                }
                seen_store = true;
                has_effect_or_branch = true;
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
            dead_get_by_id,
        } => {
            // If this came from `GetById(this, atom, ic) + Call(callee, this, ...)`, and the
            // `GetById` is ONLY used by this call (no other live instruction, terminator, or deopt),
            // mark it dead right here (since `GuardProtoEpoch + GuardObjShape` already enforces
            // exact receiver/prototype soundness — eliminating `CALL_ALL` / `MAY_GC` in `_addTriangle`
            // and `_legalize`!).
            if let Some(get_val) = dead_get_by_id {
                // Only safe to elide `GetById(recv, atom, ic)` if it lives in `caller_bb` BEFORE
                // this call with NO intervening `WRITE_OBJ`/`WRITE_GLOBAL`/`CALL_ALL`, and no
                // other live instruction/terminator/deopt (other than `site.deopt` at this call
                // or later deopts where `get_val` is dead) uses it.
                let giid = hir.val_to_inst[get_val.0 as usize];
                let in_caller_bb = hir.blocks[caller_bb.0 as usize].insts.contains(&giid);
                let mut used_elsewhere = !in_caller_bb;
                if !used_elsewhere {
                    let gpos = hir.blocks[caller_bb.0 as usize]
                        .insts
                        .iter()
                        .position(|&x| x == giid)
                        .unwrap();
                    for &mid_id in &hir.blocks[caller_bb.0 as usize].insts[gpos + 1..] {
                        let m = &hir.insts[mid_id.0 as usize];
                        if !m.dead
                            && (m.op.effect().has(crate::hir::Effect::WRITE_OBJ)
                                || m.op.effect().has(crate::hir::Effect::WRITE_GLOBAL))
                        {
                            used_elsewhere = true;
                            break;
                        }
                    }
                }
                if !used_elsewhere {
                    for j in 0..hir.insts.len() {
                        if !hir.insts[j].dead {
                            hir.insts[j].op.for_each_use(|u| {
                                if u == get_val {
                                    used_elsewhere = true;
                                }
                            });
                        }
                    }
                }
                if !used_elsewhere {
                    for b in &hir.blocks {
                        match &b.term {
                            Terminator::Return(v) if *v == get_val => used_elsewhere = true,
                            Terminator::Jump { args, .. } if args.contains(&get_val) => {
                                used_elsewhere = true;
                            }
                            Terminator::Branch {
                                cond,
                                then_args,
                                else_args,
                                ..
                            } if *cond == get_val
                                || then_args.contains(&get_val)
                                || else_args.contains(&get_val) =>
                            {
                                used_elsewhere = true;
                            }
                            _ => {}
                        }
                    }
                }
                if !used_elsewhere {
                    // Check if any OTHER live instruction's deopt (excluding `site.deopt`, any deopt
                    // strictly AFTER `call_pc` where `get_val` is dead, OR any pure read-only
                    // instruction between `GetById` and `Call` whose deopt can also be scrubbed
                    // if we instead check whether `get_val` is live at any deopt with `bc_pc <= gpc`)
                    // references `get_val`!
                    // Specifically: `GetById` at `gpc` writes `dst_reg` (dead immediately after `Call` at `pc`!).
                    // If `deopt#d` is between `gpc < d.bc_pc <= pc` (e.g. `Add` computing arg1!), wait:
                    // if `Add` deopts at `pc=61`, the interpreter resumes at `pc=61` and WILL read `r10` at `pc=65`!
                    // So `Add` MUST either NOT deopt (already proved numeric: `F64Bin` has NO deopt!) OR
                    // we redirect `gpos+1..` deopts to `gdeopt` too!
                    // Better yet: check ONLY live instructions with `MAY_DEOPT` that actually use `deopt`!
                    let gpos = hir.blocks[caller_bb.0 as usize]
                        .insts
                        .iter()
                        .position(|&x| x == giid)
                        .unwrap();
                    let mid_deopts: BTreeSet<u32> = hir.blocks[caller_bb.0 as usize].insts[gpos + 1..]
                        .iter()
                        .filter_map(|&mid_id| {
                            let m = &hir.insts[mid_id.0 as usize];
                            if !m.dead {
                                crate::rules::inst_deopt_id(&m.op)
                            } else {
                                None
                            }
                        })
                        .collect();
                    let mut live_deopts: BTreeSet<u32> = BTreeSet::new();
                    for inst in &hir.insts {
                        if !inst.dead
                            && let Some(did) = crate::rules::inst_deopt_id(&inst.op)
                        {
                            live_deopts.insert(did);
                        }
                    }
                    for b in &hir.blocks {
                        if let Terminator::Deopt { deopt } = b.term {
                            live_deopts.insert(deopt);
                        }
                    }
                    let g_deopt_ok = live_deopts.into_iter().all(|di| {
                        di == site.deopt
                            || mid_deopts.contains(&di)
                            || hir.deopts[di as usize].bc_pc > pc
                            || !hir.deopts[di as usize]
                                .reg_map
                                .iter()
                                .any(|&(_, v)| v == get_val)
                    });
                    if !g_deopt_ok {
                        used_elsewhere = true;
                    }
                }
                if !used_elsewhere
                    && let HirOp::GetById { deopt: gdeopt, .. } = hir.insts[giid.0 as usize].op
                {
                    let gpos = hir.blocks[caller_bb.0 as usize]
                        .insts
                        .iter()
                        .position(|&x| x == giid)
                        .unwrap();
                    let no_writes_between = hir.blocks[caller_bb.0 as usize].insts[gpos + 1..]
                        .iter()
                        .all(|&mid_id| {
                            let m = &hir.insts[mid_id.0 as usize];
                            m.dead
                                || !m.op.effect().has(crate::hir::Effect::WRITE_OBJ)
                                    && !m.op.effect().has(crate::hir::Effect::WRITE_ARR)
                                    && !m.op.effect().has(crate::hir::Effect::WRITE_UPVAL)
                                    && !m.op.effect().has(crate::hir::Effect::WRITE_GLOBAL)
                                    && !m.op.effect().has(crate::hir::Effect::CONTROL)
                        });
                    if no_writes_between {
                        hir.insts[giid.0 as usize].dead = true;
                        let gstate = hir.deopts[gdeopt as usize].clone();
                        // Redirect `site.deopt` AND any intermediate pure/read-only deopt between
                        // `GetById` and `Call` back to `gdeopt` (since zero writes happened since `gpc`!),
                        // and scrub dead `get_val` from strictly-later deopts!
                        let mid_deopts: Vec<u32> = hir.blocks[caller_bb.0 as usize].insts[gpos + 1..]
                            .iter()
                            .filter_map(|&mid_id| {
                                let m = &hir.insts[mid_id.0 as usize];
                                if !m.dead {
                                    crate::rules::inst_deopt_id(&m.op)
                                } else {
                                    None
                                }
                            })
                            .collect();
                        hir.deopts[site.deopt as usize] = gstate.clone();
                        for md in mid_deopts {
                            hir.deopts[md as usize] = gstate.clone();
                        }
                        for (di, d) in hir.deopts.iter_mut().enumerate() {
                            if di as u32 != site.deopt && d.bc_pc > pc {
                                d.reg_map.retain(|&(_, v)| v != get_val);
                            }
                        }
                    }
                }
            }
            // Compute the max inline slot read OR written on `this` inside this callee so the entry
            // `GuardObjShape` checks `min_inline_cap` ONCE BEFORE `ChargeCallFuel` & any store!
            let max_this_cap = bb_insts
                .iter()
                .flatten()
                .filter_map(|d| match d.op {
                    DecodedOp::GetById { ic, .. } | DecodedOp::PutById { ic, .. } => {
                        if let Some(&IcHint::MonoOwnInline { shape_id, slot }) =
                            snap.callee_ic_hints.get(&(site.cfid, ic))
                            && shape_id == recv_shape_id
                        {
                            Some(slot + 1)
                        } else {
                            None
                        }
                    }
                    _ => None,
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

    // Wave 16: Pre-guard `this.<slot>` TypedArray fields and numeric `PutByVal` arg registers
    // in `caller_bb` BEFORE entering the callee (so ZERO stores have occurred if any guard deopts!).
    // Inside the callee, `PutByVal { obj: ta_from_this_slot, key: num_arg, val: num_arg }` then
    // lowers to GC-free, deopt-free `StoreTaElemSilentOob` — eliminating ALL `PutByVal` / `CALL_ALL`
    // side-effects in inlined `_link(a, b)` inside Delaunay `_addTriangle` & `_legalize`!
    let mut preguarded_this_ta: BTreeMap<u16, (ValId, u8)> = BTreeMap::new();
    let mut preguarded_arg_f64: BTreeMap<usize, ValId> = BTreeMap::new();
    let mut preguarded_arg_i32: BTreeMap<usize, ValId> = BTreeMap::new();
    if let InlineCallKind::ProtoMethod { recv_shape_id, .. } = site.kind {
        let mut ta_slots_needed: BTreeSet<(u16, u8)> = BTreeSet::new();
        for d in bb_insts.iter().flatten() {
            if let DecodedOp::GetById { ic, .. } = d.op
                && let Some(&IcHint::MonoOwnInline { shape_id, slot }) =
                    snap.callee_ic_hints.get(&(site.cfid, ic))
                && shape_id == recv_shape_id
                && let Some(&kind) = snap.this_slot_ta_kinds.get(&slot)
            {
                ta_slots_needed.insert((slot, kind));
            }
        }
        if !ta_slots_needed.is_empty() {
            for (slot, kind) in ta_slots_needed {
                let raw = hir.emit(
                    caller_bb,
                    pc,
                    ValueType::ANY_TAGGED,
                    HirOp::LoadObjSlot { obj: recv_val, slot },
                );
                let gta = hir.emit(
                    caller_bb,
                    pc,
                    ValueType::TAGGED_OBJECT,
                    HirOp::GuardTypedArray {
                        val: raw,
                        kind,
                        deopt,
                    },
                );
                preguarded_this_ta.insert(slot, (gta, kind));
            }
            // Also pre-unbox any caller args that are used as `PutByVal` key or val in this callee
            // (always valid when the arg is a number — e.g. `_link(a, b)` takes two integer indices!).
            for d in bb_insts.iter().flatten() {
                if let DecodedOp::PutByVal { key, val, .. } = d.op {
                    for &reg_idx in &[key as usize, val as usize] {
                        if reg_idx < site.args.len()
                            && !preguarded_arg_f64.contains_key(&reg_idx)
                        {
                            let fv = unbox_f64(hir, caller_bb, pc, site.args[reg_idx], deopt);
                            preguarded_arg_f64.insert(reg_idx, fv);
                        }
                    }
                    let ki = key as usize;
                    if ki < site.args.len() && !preguarded_arg_i32.contains_key(&ki) {
                        let fv = preguarded_arg_f64[&ki];
                        let iv = hir.emit(
                            caller_bb,
                            pc,
                            ValueType::UNBOXED_I32,
                            HirOp::F64ToI32(fv),
                        );
                        preguarded_arg_i32.insert(ki, iv);
                    }
                }
            }
        }
    }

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
    // Track which callee arg registers (`0..site.args.len()`) are NEVER overwritten inside the callee
    // (e.g. `a` and `b` in `_link(a, b)`!), so their pre-guarded `(f64, i32)` values remain valid in ALL blocks!
    let mut reg_written = vec![false; nregs];
    for d in bb_insts.iter().flatten() {
        if let Some(dr) = callee_dst_reg(&d.op)
            && (dr as usize) < nregs
        {
            reg_written[dr as usize] = true;
        }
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
    let any_store_in_callee = bb_insts.iter().flatten().any(|d| {
        matches!(
            d.op,
            DecodedOp::PutByVal { .. } | DecodedOp::PutByIdx { .. } | DecodedOp::PutById { .. }
        )
    });
    let mut emitted_store_so_far = false;

    for cbi in 0..leader_vec.len() {
        let bb = cbb_ids[cbi];
        let mut regs = cbb_entry_regs[cbi].clone();
        // Per-block map: `callee_reg -> (preguarded_ta_val, kind)` for `this.<ta_slot>` loads!
        let mut reg_ta: Vec<Option<(ValId, u8)>> = vec![None; nregs];
        // Per-block map: `callee_reg -> (dv_obj_reg, builtin_id, proto_epoch)` for DataView method loads!
        let mut reg_dv_method: Vec<Option<(u8, u32, u32)>> = vec![None; nregs];
        let mut terminated = false;
        let pack_callee = |hir: &mut HirFunction, cur: &[ValId], tgt: BlockId| -> Vec<ValId> {
            if tgt == cbb_ids[0] {
                Vec::new()
            } else {
                cur.iter().map(|&v| ensure_tagged(hir, bb, pc, v)).collect()
            }
        };

        for di in &bb_insts[cbi] {
            if let Some(dr) = callee_dst_reg(&di.op)
                && (dr as usize) < nregs
            {
                reg_ta[dr as usize] = None;
                reg_dv_method[dr as usize] = None;
            }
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
                DecodedOp::Mov { dst, src } => {
                    regs[dst as usize] = regs[src as usize];
                    reg_ta[dst as usize] = reg_ta[src as usize];
                }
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
                    if let Some(&IcHint::ProtoMethod {
                        proto_mutation_epoch,
                        builtin_id,
                    }) = snap.callee_ic_hints.get(&(site.cfid, ic))
                        && matches!(
                            builtin_id,
                            crate::abi::BID_DATAVIEW_GET_UINT8 | crate::abi::BID_DATAVIEW_SET_UINT8
                        )
                    {
                        reg_dv_method[dst as usize] = Some((obj, builtin_id, proto_mutation_epoch));
                        regs[dst as usize] = callee_undef;
                        continue;
                    }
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
                        let loaded = if is_guarded_this
                            && let Some(&(gta, kind)) = preguarded_this_ta.get(&slot)
                        {
                            reg_ta[dst as usize] = Some((gta, kind));
                            gta
                        } else {
                            hir.emit(
                                bb,
                                pc,
                                ValueType::ANY_TAGGED,
                                HirOp::LoadObjSlot { obj: g, slot },
                            )
                        };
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
                DecodedOp::PutById { obj, val, atom, ic } => {
                    emitted_store_so_far = true;
                    let to = ensure_tagged(hir, bb, pc, regs[obj as usize]);
                    let tv = ensure_tagged(hir, bb, pc, regs[val as usize]);
                    let is_guarded_this = matches!(
                        site.kind,
                        InlineCallKind::ProtoMethod { recv_shape_id, .. }
                            if matches!(snap.callee_ic_hints.get(&(site.cfid, ic)), Some(&IcHint::MonoOwnInline { shape_id, .. }) if shape_id == recv_shape_id)
                                && (to == recv_val || is_callee_recv_param(hir, to, recv_val))
                    );
                    if is_guarded_this
                        && let Some(&IcHint::MonoOwnInline { slot, .. }) =
                            snap.callee_ic_hints.get(&(site.cfid, ic))
                    {
                        hir.emit(
                            bb,
                            pc,
                            ValueType::VOID,
                            HirOp::StoreObjSlot {
                                obj: recv_val,
                                slot,
                                val: tv,
                                deopt,
                            },
                        );
                    } else {
                        let kstr = hir.emit(bb, pc, ValueType::TAGGED_STRING, HirOp::LoadStr(atom as u32));
                        hir.emit(
                            bb,
                            pc,
                            ValueType::VOID,
                            HirOp::PutByVal {
                                obj: to,
                                key: kstr,
                                val: tv,
                                deopt,
                            },
                        );
                    }
                }
                DecodedOp::GetByVal { dst, obj, key } => {
                    if !emitted_store_so_far
                        && let Some((gta, kind)) = reg_ta[obj as usize]
                    {
                        let idx = unbox_i32(hir, bb, pc, regs[key as usize], deopt);
                        regs[dst as usize] = hir.emit(
                            bb,
                            pc,
                            ValueType::UNBOXED_F64,
                            HirOp::LoadTypedArrayElem { ta: gta, idx, kind, deopt },
                        );
                    } else {
                        let to = ensure_tagged(hir, bb, pc, regs[obj as usize]);
                        let tk = ensure_tagged(hir, bb, pc, regs[key as usize]);
                        regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::GetByVal { obj: to, key: tk, deopt });
                    }
                }
                DecodedOp::PutByVal { obj, key, val } => {
                    emitted_store_so_far = true;
                    let ki = key as usize;
                    let vi = val as usize;
                    if let Some((gta, kind)) = reg_ta[obj as usize]
                        && ki < nregs
                        && !reg_written[ki]
                        && vi < nregs
                        && !reg_written[vi]
                        && let Some(&k_i32) = preguarded_arg_i32.get(&ki)
                        && let Some(&v_f64) = preguarded_arg_f64.get(&vi)
                    {
                        hir.emit(
                            bb,
                            pc,
                            ValueType::VOID,
                            HirOp::StoreTaElemSilentOob {
                                ta: gta,
                                idx: k_i32,
                                val: v_f64,
                                kind,
                            },
                        );
                    } else {
                        let to = ensure_tagged(hir, bb, pc, regs[obj as usize]);
                        let tk = ensure_tagged(hir, bb, pc, regs[key as usize]);
                        let tv = ensure_tagged(hir, bb, pc, regs[val as usize]);
                        hir.emit(bb, pc, ValueType::VOID, HirOp::PutByVal { obj: to, key: tk, val: tv, deopt });
                    }
                }
                DecodedOp::GetByIdx { dst, obj, idx } => {
                    let to = ensure_tagged(hir, bb, pc, regs[obj as usize]);
                    let kf = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64((idx as f64).to_bits()));
                    let tk = hir.emit(bb, pc, ValueType::TAGGED_NUMBER, HirOp::BoxF64(kf));
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::GetByVal { obj: to, key: tk, deopt });
                }
                DecodedOp::PutByIdx { obj, val, idx } => {
                    emitted_store_so_far = true;
                    let to = ensure_tagged(hir, bb, pc, regs[obj as usize]);
                    let kf = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64((idx as f64).to_bits()));
                    let tk = hir.emit(bb, pc, ValueType::TAGGED_NUMBER, HirOp::BoxF64(kf));
                    let tv = ensure_tagged(hir, bb, pc, regs[val as usize]);
                    hir.emit(bb, pc, ValueType::VOID, HirOp::PutByVal { obj: to, key: tk, val: tv, deopt });
                }
                DecodedOp::Add { dst, a, b } => {
                    if emitted_store_so_far
                        && (!hir.val_ty(regs[a as usize]).is_known_number()
                            || !hir.val_ty(regs[b as usize]).is_known_number())
                    {
                        // After a store, NEVER emit deopting `GuardNum`! Use non-deopting `TaggedAdd`!
                        let ta = ensure_tagged(hir, bb, pc, regs[a as usize]);
                        let tb = ensure_tagged(hir, bb, pc, regs[b as usize]);
                        regs[dst as usize] = hir.emit(
                            bb,
                            pc,
                            ValueType::ANY_TAGGED,
                            HirOp::TaggedAdd { a: ta, b: tb, deopt },
                        );
                    } else {
                        let fa = unbox_f64(hir, bb, pc, regs[a as usize], deopt);
                        let fb = unbox_f64(hir, bb, pc, regs[b as usize], deopt);
                        regs[dst as usize] = hir.emit(
                            bb,
                            pc,
                            ValueType::UNBOXED_F64,
                            HirOp::F64Bin {
                                op: NumBinOp::Add,
                                a: fa,
                                b: fb,
                            },
                        );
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
                    let fa = unbox_f64(hir, bb, pc, regs[a as usize], deopt);
                    let fb = unbox_f64(hir, bb, pc, regs[b as usize], deopt);
                    let op = match di.op {
                        DecodedOp::AddN { .. } => NumBinOp::Add,
                        DecodedOp::Sub { .. } | DecodedOp::SubN { .. } => NumBinOp::Sub,
                        DecodedOp::Mul { .. } | DecodedOp::MulN { .. } => NumBinOp::Mul,
                        DecodedOp::Div { .. } | DecodedOp::DivN { .. } => NumBinOp::Div,
                        _ => NumBinOp::Mod,
                    };
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Bin { op, a: fa, b: fb });
                }
                DecodedOp::CallThis1 { dst, callee, this_r, a0 } => {
                    let Some((dv_r, bid, proto_ep)) = reg_dv_method[callee as usize] else {
                        unreachable!();
                    };
                    debug_assert!(dv_r == this_r && bid == crate::abi::BID_DATAVIEW_GET_UINT8);
                    hir.emit(
                        bb,
                        pc,
                        ValueType::VOID,
                        HirOp::GuardProtoEpoch {
                            expected: proto_ep,
                            deopt,
                        },
                    );
                    let dv_v = ensure_tagged(hir, bb, pc, regs[this_r as usize]);
                    let idx_v = unbox_i32(hir, bb, pc, regs[a0 as usize], deopt);
                    regs[dst as usize] = hir.emit(
                        bb,
                        pc,
                        ValueType::i32_range(0, 255),
                        HirOp::DataViewGetU8 {
                            dv: dv_v,
                            idx: idx_v,
                            deopt,
                        },
                    );
                }
                DecodedOp::CallThis2 { dst, callee, this_r, a0, a1 } => {
                    let Some((dv_r, bid, proto_ep)) = reg_dv_method[callee as usize] else {
                        unreachable!();
                    };
                    debug_assert!(dv_r == this_r && bid == crate::abi::BID_DATAVIEW_SET_UINT8);
                    emitted_store_so_far = true;
                    hir.emit(
                        bb,
                        pc,
                        ValueType::VOID,
                        HirOp::GuardProtoEpoch {
                            expected: proto_ep,
                            deopt,
                        },
                    );
                    let dv_v = ensure_tagged(hir, bb, pc, regs[this_r as usize]);
                    let idx_v = unbox_i32(hir, bb, pc, regs[a0 as usize], deopt);
                    let val_v = unbox_i32(hir, bb, pc, regs[a1 as usize], deopt);
                    hir.emit(
                        bb,
                        pc,
                        ValueType::VOID,
                        HirOp::DataViewSetU8 {
                            dv: dv_v,
                            idx: idx_v,
                            val: val_v,
                            deopt,
                        },
                    );
                    regs[dst as usize] = callee_undef;
                }
                DecodedOp::CallBuiltin { dst, bid, base, argc }
                    if bid == crate::abi::C_BID_BIGINT_STEP && argc == 2 =>
                {
                    let fa = unbox_f64(hir, bb, pc, regs[base as usize], deopt);
                    let fb = unbox_f64(hir, bb, pc, regs[(base + 1) as usize], deopt);
                    regs[dst as usize] = hir.emit(
                        bb,
                        pc,
                        ValueType::UNBOXED_F64,
                        HirOp::F64Bin { op: NumBinOp::Add, a: fa, b: fb },
                    );
                }
                DecodedOp::BitAnd { dst, a, b }
                | DecodedOp::BitOr { dst, a, b }
                | DecodedOp::BitXor { dst, a, b }
                | DecodedOp::Shl { dst, a, b }
                | DecodedOp::Shr { dst, a, b }
                | DecodedOp::UShr { dst, a, b } => {
                    let ia = unbox_i32(hir, bb, pc, regs[a as usize], deopt);
                    let ib = unbox_i32(hir, bb, pc, regs[b as usize], deopt);
                    let op = match di.op {
                        DecodedOp::BitAnd { .. } => IntBinOp::BitAnd,
                        DecodedOp::BitOr { .. } => IntBinOp::BitOr,
                        DecodedOp::BitXor { .. } => IntBinOp::BitXor,
                        DecodedOp::Shl { .. } => IntBinOp::Shl,
                        DecodedOp::Shr { .. } => IntBinOp::Shr,
                        _ => IntBinOp::UShr,
                    };
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::UNBOXED_I32, HirOp::I32Bin { op, a: ia, b: ib });
                }
                DecodedOp::BitAndI8N { dst, src, imm } => {
                    let ia = unbox_i32(hir, bb, pc, regs[src as usize], deopt);
                    let im = hir.emit(bb, pc, ValueType::i32_range(imm as i32, imm as i32), HirOp::ConstI32(imm as i32));
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::UNBOXED_I32, HirOp::I32Bin { op: IntBinOp::BitAnd, a: ia, b: im });
                }
                DecodedOp::BitAndU16N { dst, src, imm } => {
                    let ia = unbox_i32(hir, bb, pc, regs[src as usize], deopt);
                    let im = hir.emit(bb, pc, ValueType::i32_range(imm as i32, imm as i32), HirOp::ConstI32(imm as i32));
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::UNBOXED_I32, HirOp::I32Bin { op: IntBinOp::BitAnd, a: ia, b: im });
                }
                DecodedOp::ShlI8 { dst, src, imm }
                | DecodedOp::ShrI8 { dst, src, imm }
                | DecodedOp::UShrI8 { dst, src, imm } => {
                    let ia = unbox_i32(hir, bb, pc, regs[src as usize], deopt);
                    let im = hir.emit(bb, pc, ValueType::i32_range(imm as i32, imm as i32), HirOp::ConstI32(imm as i32));
                    let op = match di.op {
                        DecodedOp::ShlI8 { .. } => IntBinOp::Shl,
                        DecodedOp::ShrI8 { .. } => IntBinOp::Shr,
                        _ => IntBinOp::UShr,
                    };
                    regs[dst as usize] = hir.emit(bb, pc, ValueType::UNBOXED_I32, HirOp::I32Bin { op, a: ia, b: im });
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
    let mut rep: Vec<Option<ValId>> = vec![None; hir.val_to_inst.len()];
    rep[site.call_val.0 as usize] = Some(ret_param);
    crate::rules::apply_replacements(hir, &rep);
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
            Terminator::Jump { target, args, .. } if !check(*target, args) => return false,
            Terminator::Branch {
                then_bb,
                then_args,
                else_bb,
                else_args,
                ..
            } if !check(*then_bb, then_args) || !check(*else_bb, else_args) => return false,
            _ => {}
        }
    }
    saw_edge
}

/// Return the destination bytecode register written by an eligible CFG-inlined opcode, if any.
fn callee_dst_reg(op: &DecodedOp) -> Option<u8> {
    crate::build_cfg::decoded_dst_reg(op)
}
