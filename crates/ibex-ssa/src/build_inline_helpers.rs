//! Dead `GetById` elision & eligibility analysis helpers split out of `build_inline_cfg.rs`
//! so every module stays comfortably under the 1,500-line structural cap (`rules/RULES.md`).

use crate::abi::VAL_ETAG_UNDEFINED;
use crate::build_calls::{ensure_tagged, unbox_f64, unbox_i32};
use crate::hir::{BlockId, CmpOp, HirFunction, HirOp, NumBinOp, Terminator, ValId, ValueType};
use crate::snapshot::{FeedbackSnapshot, IcHint};
use ibex_bc::decode::{DecodedOp, decode_all};
use ibex_bc::format::ModuleView;
use std::collections::BTreeSet;

/// If an inlined `ProtoMethod` call came from `GetById(this, atom, ic) + Call(callee, this, ...)`,
/// and the `GetById` is ONLY used by this call (with no intervening writes and no earlier/other
/// live deopt references), mark it dead and redirect `site_deopt` (and intermediate pure deopts)
/// back to the `GetById`'s own `DeoptState`!
pub(crate) fn try_elide_dead_proto_get_by_id(
    hir: &mut HirFunction,
    caller_bb: BlockId,
    get_val: ValId,
    call_pc: u32,
    site_deopt: u32,
) {
    let giid = hir.val_to_inst[get_val.0 as usize];
    let Some(gpos) = hir.blocks[caller_bb.0 as usize]
        .insts
        .iter()
        .position(|&x| x == giid)
    else {
        return;
    };
    for &mid_id in &hir.blocks[caller_bb.0 as usize].insts[gpos + 1..] {
        let m = &hir.insts[mid_id.0 as usize];
        if !m.dead
            && (m.op.effect().has(crate::hir::Effect::WRITE_OBJ)
                || m.op.effect().has(crate::hir::Effect::WRITE_ARR)
                || m.op.effect().has(crate::hir::Effect::WRITE_UPVAL)
                || m.op.effect().has(crate::hir::Effect::WRITE_GLOBAL)
                || m.op.effect().has(crate::hir::Effect::CONTROL))
        {
            return;
        }
    }
    for j in 0..hir.insts.len() {
        if !hir.insts[j].dead {
            let mut hit = false;
            hir.insts[j].op.for_each_use(|u| {
                if u == get_val {
                    hit = true;
                }
            });
            if hit {
                return;
            }
        }
    }
    for b in &hir.blocks {
        match &b.term {
            Terminator::Return(v) if *v == get_val => return,
            Terminator::Jump { args, .. } if args.contains(&get_val) => return,
            Terminator::Branch {
                cond,
                then_args,
                else_args,
                ..
            } if *cond == get_val || then_args.contains(&get_val) || else_args.contains(&get_val) => {
                return;
            }
            _ => {}
        }
    }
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
        di == site_deopt
            || mid_deopts.contains(&di)
            || hir.deopts[di as usize].bc_pc > call_pc
            || !hir.deopts[di as usize]
                .reg_map
                .iter()
                .any(|&(_, v)| v == get_val)
    });
    if !g_deopt_ok {
        return;
    }
    if let HirOp::GetById { deopt: gdeopt, .. } = hir.insts[giid.0 as usize].op {
        hir.insts[giid.0 as usize].dead = true;
        let gstate = hir.deopts[gdeopt as usize].clone();
        hir.deopts[site_deopt as usize] = gstate.clone();
        for md in mid_deopts {
            hir.deopts[md as usize] = gstate.clone();
        }
        for (di, d) in hir.deopts.iter_mut().enumerate() {
            if di as u32 != site_deopt && d.bc_pc > call_pc {
                d.reg_map.retain(|&(_, v)| v != get_val);
            }
        }
    }
}

/// Check if a callee `BlockParam` `v` receives `recv_val` on all incoming edges.
pub(crate) fn is_callee_recv_param(hir: &HirFunction, v: ValId, recv_val: ValId) -> bool {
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

/// Pre-check whether `try_inline_nested_proto_call` will definitely succeed for `cfid`,
/// so `is_eligible_cfg_callee` NEVER inlines an outer method that would hit an un-inlinable
/// nested call and emit an unconditional `Terminator::Deopt`!
pub(crate) fn is_nested_proto_callee_supported(
    view: &ModuleView<'_>,
    cfid: u32,
    snap: &FeedbackSnapshot,
) -> bool {
    let Some(meta) = view.function_meta(cfid) else {
        return false;
    };
    if meta.exc_count > 0 || meta.code_len == 0 || meta.code_len > 96 || meta.num_regs > 16 {
        return false;
    }
    let Some(code) = view.function_code(&meta) else {
        return false;
    };
    let Ok(insts) = decode_all(code) else {
        return false;
    };
    let mut cold_deopt_pc: Option<usize> = None;
    let mut skip_to_pc: Option<usize> = None;
    let mut has_store = false;
    let mut put_target: Option<(u8, u32)> = None;
    for (i, di) in insts.iter().enumerate() {
        if let Some(skip_end) = skip_to_pc {
            if di.pc < skip_end {
                continue;
            }
            skip_to_pc = None;
        }
        match di.op {
            DecodedOp::JLess { target, .. } | DecodedOp::JLessN { target, .. }
                if !has_store && cold_deopt_pc.is_none() && target > di.pc =>
            {
                let Some(next_di) = insts.get(i + 1) else {
                    return false;
                };
                let DecodedOp::Jmp { target: end_pc } = next_di.op else {
                    return false;
                };
                if target != next_di.pc + next_di.len || end_pc <= target {
                    return false;
                }
                cold_deopt_pc = Some(target);
                skip_to_pc = Some(end_pc);
            }
            DecodedOp::Add { .. }
            | DecodedOp::AddN { .. }
            | DecodedOp::AddI8N { .. } => {
                if has_store {
                    return false;
                }
            }
            DecodedOp::LoadThis(_)
            | DecodedOp::LoadZero(_)
            | DecodedOp::LoadI8 { .. }
            | DecodedOp::LoadI32 { .. }
            | DecodedOp::Mov { .. }
            | DecodedOp::GetByIdx { .. }
            | DecodedOp::GetByVal { .. }
            | DecodedOp::Ret(_)
            | DecodedOp::RetUndef => {}
            DecodedOp::CallBuiltin { bid, argc: 2, .. } if bid == crate::abi::C_BID_BIGINT_STEP => {
                if has_store {
                    return false;
                }
            }
            DecodedOp::GetById { ic, .. } => {
                if has_store {
                    return false;
                }
                if !matches!(
                    snap.callee_ic_hints.get(&(cfid, ic)),
                    Some(
                        IcHint::MonoOwnInline { .. }
                            | IcHint::MonoOwnOverflow { .. }
                            | IcHint::ProtoMethod { .. }
                    )
                ) {
                    return false;
                }
            }
            DecodedOp::PutById { obj, ic, .. } => {
                match snap.callee_ic_hints.get(&(cfid, ic)) {
                    Some(&IcHint::MonoOwnInline { shape_id, .. }) => {
                        if let Some((prev_r, prev_sh)) = put_target {
                            if prev_r != obj || prev_sh != shape_id {
                                return false;
                            }
                        } else {
                            put_target = Some((obj, shape_id));
                        }
                    }
                    Some(&IcHint::MonoOwnOverflow { shape_id, .. }) => {
                        if let Some((prev_r, prev_sh)) = put_target {
                            if prev_r != obj || prev_sh != shape_id {
                                return false;
                            }
                        } else {
                            put_target = Some((obj, shape_id));
                        }
                    }
                    _ => return false,
                }
                has_store = true;
            }
            DecodedOp::CallThis1 { callee, this_r, .. } if !has_store => {
                let ok = insts.iter().any(|p| {
                    matches!(p.op, DecodedOp::GetById { dst, obj, ic, .. }
                        if dst == callee && obj == this_r
                        && matches!(
                            snap.callee_ic_hints.get(&(cfid, ic)),
                            Some(IcHint::ProtoMethod { builtin_id, .. })
                                if matches!(
                                    *builtin_id,
                                    crate::abi::BID_DATAVIEW_GET_UINT8
                                        | crate::abi::BID_DATAVIEW_GET_UINT16
                                        | crate::abi::BID_DATAVIEW_GET_FLOAT64
                                )
                        ))
                });
                if !ok {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

pub(crate) fn nested_proto_callee_has_store(view: &ModuleView<'_>, cfid: u32) -> bool {
    let Some(meta) = view.function_meta(cfid) else {
        return true;
    };
    let Some(code) = view.function_code(&meta) else {
        return true;
    };
    let Ok(insts) = decode_all(code) else {
        return true;
    };
    insts.iter().any(|d| {
        matches!(
            d.op,
            DecodedOp::PutById { .. } | DecodedOp::PutByVal { .. } | DecodedOp::PutByIdx { .. }
        )
    })
}

/// Inline a straight-line nested `ProtoJsMethod` call inside a CFG-inlined callee
/// (e.g. `readHeadByte -> this.readU8()` or `writeU8 -> this.ensureBufferSizeToWrite(1)`!).
/// Emits into `bb` (only handles straight-line or single cold-deopt-branch callees so nested CFG
/// stays linear and fast without recursive block splitting!).
#[allow(clippy::too_many_arguments)]
pub(crate) fn try_inline_nested_proto_call(
    hir: &mut HirFunction,
    view: &ModuleView<'_>,
    snap: &FeedbackSnapshot,
    bb: BlockId,
    pc: u32,
    deopt: u32,
    recv: ValId,
    recv_shape_id: u32,
    proto_mutation_epoch: u32,
    cfid: u32,
    args: &[ValId],
) -> Option<ValId> {
    let meta = view.function_meta(cfid)?;
    if meta.exc_count > 0 || meta.code_len == 0 || meta.code_len > 96 || meta.num_regs > 16 {
        return None;
    }
    let code = view.function_code(&meta)?;
    let insts = decode_all(code).ok()?;
    let nregs = meta.num_regs as usize;
    let mut cold_deopt_pc: Option<usize> = None;
    let mut skip_to_pc: Option<usize> = None;
    let mut has_store = false;
    for (i, di) in insts.iter().enumerate() {
        if let Some(skip_end) = skip_to_pc {
            if di.pc < skip_end {
                continue;
            }
            skip_to_pc = None;
        }
        match di.op {
            DecodedOp::JLess { target, .. } | DecodedOp::JLessN { target, .. }
                if !has_store && cold_deopt_pc.is_none() && target > di.pc =>
            {
                let next_di = insts.get(i + 1)?;
                let DecodedOp::Jmp { target: end_pc } = next_di.op else {
                    return None;
                };
                if target != next_di.pc + next_di.len || end_pc <= target {
                    return None;
                }
                cold_deopt_pc = Some(target);
                skip_to_pc = Some(end_pc);
            }
            DecodedOp::LoadThis(_)
            | DecodedOp::LoadZero(_)
            | DecodedOp::LoadI8 { .. }
            | DecodedOp::LoadI32 { .. }
            | DecodedOp::Mov { .. }
            | DecodedOp::Add { .. }
            | DecodedOp::AddN { .. }
            | DecodedOp::AddI8N { .. }
            | DecodedOp::Ret(_)
            | DecodedOp::RetUndef => {}
            DecodedOp::CallBuiltin { bid, argc: 2, .. } if bid == crate::abi::C_BID_BIGINT_STEP => {}
            DecodedOp::GetById { ic, .. } => {
                if !matches!(
                    snap.callee_ic_hints.get(&(cfid, ic)),
                    Some(
                        IcHint::MonoOwnInline { .. }
                            | IcHint::MonoOwnOverflow { .. }
                            | IcHint::ProtoMethod { .. }
                    )
                ) {
                    return None;
                }
            }
            DecodedOp::GetByIdx { .. } | DecodedOp::GetByVal { .. } => {}
            DecodedOp::PutById { ic, .. } => {
                if !matches!(
                    snap.callee_ic_hints.get(&(cfid, ic)),
                    Some(IcHint::MonoOwnInline { .. } | IcHint::MonoOwnOverflow { .. })
                ) {
                    return None;
                }
                has_store = true;
            }
            DecodedOp::CallThis1 { callee, this_r, .. } if !has_store => {
                let ok = insts.iter().any(|p| {
                    matches!(p.op, DecodedOp::GetById { dst, obj, ic, .. }
                        if dst == callee && obj == this_r
                        && matches!(
                            snap.callee_ic_hints.get(&(cfid, ic)),
                            Some(IcHint::ProtoMethod { builtin_id, .. })
                                if matches!(
                                    *builtin_id,
                                    crate::abi::BID_DATAVIEW_GET_UINT8
                                        | crate::abi::BID_DATAVIEW_GET_UINT16
                                        | crate::abi::BID_DATAVIEW_GET_FLOAT64
                                )
                        ))
                });
                if !ok {
                    return None;
                }
            }
            _ => return None,
        }
    }

    let max_cap = insts
        .iter()
        .filter_map(|d| match d.op {
            DecodedOp::GetById { ic, .. } | DecodedOp::PutById { ic, .. } => {
                if let Some(&IcHint::MonoOwnInline { shape_id, slot }) =
                    snap.callee_ic_hints.get(&(cfid, ic))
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
        bb,
        pc,
        ValueType::VOID,
        HirOp::GuardProtoEpoch {
            expected: proto_mutation_epoch,
            deopt,
        },
    );
    let grecv = hir.emit(
        bb,
        pc,
        ValueType {
            shape_id: recv_shape_id,
            ..ValueType::TAGGED_OBJECT
        },
        HirOp::GuardObjShape {
            val: recv,
            shape_id: recv_shape_id,
            min_inline_cap: max_cap,
            deopt,
        },
    );
    // Defer `ChargeCallFuel { count: 2 }` (outer + nested call!) until immediately before the
    // first side-effecting store in the nested callee (or just before returning on store-free
    // paths) so ZERO fuel is ever decremented if any inner guard (`GuardObjShape`, `DataViewGet*`,
    // `GuardNum`, `GuardBounds`, `LoadObjOverflowSlot`) deopts back to caller `call_pc`!
    let mut charged_fuel = false;

    let undef = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::ConstTagged(VAL_ETAG_UNDEFINED));
    let mut regs = vec![undef; nregs];
    for (i, &av) in args.iter().enumerate() {
        if i < nregs {
            regs[i] = av;
        }
    }
    let mut reg_dv: Vec<Option<(u8, u32, u32)>> = vec![None; nregs];
    // Pre-compute max inline slot written to any non-`this` target register so we emit ONE
    // `GuardObjShape(target, shape_id, max_slot + 1)` BEFORE the first store (`StoreObjSlot`)!
    let mut max_put_cap_by_reg: [u16; 16] = [0; 16];
    for di in &insts {
        if let DecodedOp::PutById { obj, ic, .. } = di.op
            && (obj as usize) < 16
            && let Some(&IcHint::MonoOwnInline { slot, .. }) = snap.callee_ic_hints.get(&(cfid, ic))
        {
            max_put_cap_by_reg[obj as usize] = max_put_cap_by_reg[obj as usize].max(slot + 1);
        }
    }
    let mut guarded_put_obj: Option<(u8, u32, ValId)> = None;
    let mut emitted_store = false;
    let mut skip_end_pc: Option<usize> = None;
    for (i, di) in insts.iter().enumerate() {
        if let Some(se) = skip_end_pc {
            if di.pc < se {
                continue;
            }
            skip_end_pc = None;
        }
        match di.op {
            DecodedOp::LoadThis(d) => regs[d as usize] = grecv,
            DecodedOp::LoadZero(d) => {
                regs[d as usize] = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64(0.0f64.to_bits()));
            }
            DecodedOp::LoadI8 { dst, imm } => {
                regs[dst as usize] = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64((imm as f64).to_bits()));
            }
            DecodedOp::LoadI32 { dst, imm } => {
                regs[dst as usize] = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64((imm as f64).to_bits()));
            }
            DecodedOp::Mov { dst, src } => regs[dst as usize] = regs[src as usize],
            DecodedOp::Add { dst, a, b } | DecodedOp::AddN { dst, a, b } => {
                let fa = unbox_f64(hir, bb, pc, regs[a as usize], deopt);
                let fb = unbox_f64(hir, bb, pc, regs[b as usize], deopt);
                regs[dst as usize] = hir.emit(
                    bb,
                    pc,
                    ValueType::UNBOXED_F64,
                    HirOp::F64Bin { op: NumBinOp::Add, a: fa, b: fb },
                );
            }
            DecodedOp::AddI8N { dst, src, imm } => {
                let fa = unbox_f64(hir, bb, pc, regs[src as usize], deopt);
                let fb = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64((imm as f64).to_bits()));
                regs[dst as usize] = hir.emit(
                    bb,
                    pc,
                    ValueType::UNBOXED_F64,
                    HirOp::F64Bin { op: NumBinOp::Add, a: fa, b: fb },
                );
            }
            DecodedOp::CallBuiltin { dst, bid, base, argc: 2 }
                if bid == crate::abi::C_BID_BIGINT_STEP =>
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
            DecodedOp::GetById { dst, obj, ic, .. } => {
                match snap.callee_ic_hints.get(&(cfid, ic)).copied() {
                    Some(IcHint::ProtoMethod {
                        proto_mutation_epoch: pe,
                        builtin_id,
                    }) => {
                        reg_dv[dst as usize] = Some((obj, builtin_id, pe));
                        regs[dst as usize] = undef;
                    }
                    Some(IcHint::MonoOwnInline { shape_id, slot }) => {
                        let to = ensure_tagged(hir, bb, pc, regs[obj as usize]);
                        let g = if to == grecv && shape_id == recv_shape_id {
                            grecv
                        } else {
                            hir.emit(
                                bb,
                                pc,
                                ValueType { shape_id, ..ValueType::TAGGED_OBJECT },
                                HirOp::GuardObjShape {
                                    val: to,
                                    shape_id,
                                    min_inline_cap: slot + 1,
                                    deopt,
                                },
                            )
                        };
                        regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::LoadObjSlot { obj: g, slot });
                    }
                    Some(IcHint::MonoOwnOverflow { shape_id, ov_slot }) => {
                        let to = ensure_tagged(hir, bb, pc, regs[obj as usize]);
                        let g = if to == grecv && shape_id == recv_shape_id {
                            grecv
                        } else {
                            hir.emit(
                                bb,
                                pc,
                                ValueType { shape_id, ..ValueType::TAGGED_OBJECT },
                                HirOp::GuardObjShape {
                                    val: to,
                                    shape_id,
                                    min_inline_cap: 0,
                                    deopt,
                                },
                            )
                        };
                        regs[dst as usize] = hir.emit(
                            bb,
                            pc,
                            ValueType::ANY_TAGGED,
                            HirOp::LoadObjOverflowSlot { obj: g, ov_slot, deopt },
                        );
                    }
                    _ => return None,
                }
            }
            DecodedOp::GetByIdx { dst, obj, idx } => {
                let to = ensure_tagged(hir, bb, pc, regs[obj as usize]);
                let kf = hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::ConstF64((idx as f64).to_bits()));
                let tk = hir.emit(bb, pc, ValueType::TAGGED_NUMBER, HirOp::BoxF64(kf));
                regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::GetByVal { obj: to, key: tk, deopt });
            }
            DecodedOp::GetByVal { dst, obj, key } => {
                let to = ensure_tagged(hir, bb, pc, regs[obj as usize]);
                let tk = ensure_tagged(hir, bb, pc, regs[key as usize]);
                regs[dst as usize] = hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::GetByVal { obj: to, key: tk, deopt });
            }
            DecodedOp::PutById { obj, val, ic, .. } => {
                let to = ensure_tagged(hir, bb, pc, regs[obj as usize]);
                let tv = ensure_tagged(hir, bb, pc, regs[val as usize]);
                match snap.callee_ic_hints.get(&(cfid, ic)).copied() {
                    Some(IcHint::MonoOwnInline { shape_id, slot }) => {
                        let g = if to == grecv && shape_id == recv_shape_id {
                            grecv
                        } else if let Some((gr, gsh, gval)) = guarded_put_obj
                            && gr == obj
                            && gsh == shape_id
                        {
                            gval
                        } else if !emitted_store {
                            let cap = max_put_cap_by_reg[obj as usize].max(slot + 1);
                            let gv = hir.emit(
                                bb,
                                pc,
                                ValueType { shape_id, ..ValueType::TAGGED_OBJECT },
                                HirOp::GuardObjShape {
                                    val: to,
                                    shape_id,
                                    min_inline_cap: cap,
                                    deopt,
                                },
                            );
                            guarded_put_obj = Some((obj, shape_id, gv));
                            gv
                        } else {
                            return None;
                        };
                        if !charged_fuel {
                            hir.emit(bb, pc, ValueType::VOID, HirOp::ChargeCallFuel { count: 2, deopt });
                            charged_fuel = true;
                        }
                        emitted_store = true;
                        hir.emit(bb, pc, ValueType::VOID, HirOp::StoreObjSlot { obj: g, slot, val: tv, deopt });
                    }
                    Some(IcHint::MonoOwnOverflow { shape_id, ov_slot })
                        if to == grecv && shape_id == recv_shape_id =>
                    {
                        if !charged_fuel {
                            hir.emit(bb, pc, ValueType::VOID, HirOp::ChargeCallFuel { count: 2, deopt });
                            charged_fuel = true;
                        }
                        emitted_store = true;
                        hir.emit(
                            bb,
                            pc,
                            ValueType::VOID,
                            HirOp::StoreObjOverflowSlot { obj: grecv, ov_slot, val: tv, deopt },
                        );
                    }
                    _ => return None,
                }
            }
            DecodedOp::CallThis1 { dst, callee, this_r, a0 } => {
                let (_, bid, pe) = reg_dv[callee as usize]?;
                hir.emit(bb, pc, ValueType::VOID, HirOp::GuardProtoEpoch { expected: pe, deopt });
                let dv_v = ensure_tagged(hir, bb, pc, regs[this_r as usize]);
                let idx_v = unbox_i32(hir, bb, pc, regs[a0 as usize], deopt);
                regs[dst as usize] = match bid {
                    crate::abi::BID_DATAVIEW_GET_UINT8 => hir.emit(
                        bb,
                        pc,
                        ValueType::i32_range(0, 255),
                        HirOp::DataViewGetU8 { dv: dv_v, idx: idx_v, deopt },
                    ),
                    crate::abi::BID_DATAVIEW_GET_UINT16 => hir.emit(
                        bb,
                        pc,
                        ValueType::i32_range(0, 65535),
                        HirOp::DataViewGetU16Be { dv: dv_v, idx: idx_v, deopt },
                    ),
                    crate::abi::BID_DATAVIEW_GET_FLOAT64 => hir.emit(
                        bb,
                        pc,
                        ValueType::UNBOXED_F64,
                        HirOp::DataViewGetF64Be { dv: dv_v, idx: idx_v, deopt },
                    ),
                    _ => return None,
                };
            }
            DecodedOp::JLess { a, b, .. } | DecodedOp::JLessN { a, b, .. } => {
                let fa = unbox_f64(hir, bb, pc, regs[a as usize], deopt);
                let fb = unbox_f64(hir, bb, pc, regs[b as usize], deopt);
                let is_less = hir.emit(
                    bb,
                    pc,
                    ValueType::UNBOXED_BOOL,
                    HirOp::F64Cmp { op: CmpOp::Lt, a: fa, b: fb },
                );
                let one = hir.emit(bb, pc, ValueType::i32_range(1, 1), HirOp::ConstI32(1));
                hir.emit(bb, pc, ValueType::VOID, HirOp::GuardBounds { idx: is_less, len: one, deopt });
                if let DecodedOp::Jmp { target: end_pc } = insts[i + 1].op {
                    skip_end_pc = Some(end_pc);
                }
            }
            DecodedOp::Ret(r) => {
                if !charged_fuel {
                    hir.emit(bb, pc, ValueType::VOID, HirOp::ChargeCallFuel { count: 2, deopt });
                }
                return Some(regs[r as usize]);
            }
            DecodedOp::RetUndef => {
                if !charged_fuel {
                    hir.emit(bb, pc, ValueType::VOID, HirOp::ChargeCallFuel { count: 2, deopt });
                }
                return Some(undef);
            }
            _ => return None,
        }
    }
    if !charged_fuel {
        hir.emit(bb, pc, ValueType::VOID, HirOp::ChargeCallFuel { count: 2, deopt });
    }
    Some(undef)
}

pub(crate) const MAX_INLINE_CFG_BYTES: u32 = 160;
pub(crate) const MAX_INLINE_CFG_INSTS: usize = 48;

pub(crate) fn is_eligible_cfg_callee(
    view: &ModuleView<'_>,
    cfid: u32,
    snap: &FeedbackSnapshot,
    is_proto_method: bool,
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
    let mut seen_nested_call = false;
    let mut has_effect_or_branch = false;
    for di in &insts {
        if let Some(target) = crate::build_cfg::branch_target(&di.op) {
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
                if !matches!(
                    snap.callee_ic_hints.get(&(cfid, ic)),
                    Some(IcHint::MonoOwnInline { .. } | IcHint::MonoOwnOverflow { .. })
                ) {
                    return false;
                }
                seen_store = true;
                has_effect_or_branch = true;
            }
            DecodedOp::GetById { ic, .. } => {
                let _ = (ic, snap);
            }
            DecodedOp::GetByVal { .. } | DecodedOp::GetByIdx { .. } => {
                has_effect_or_branch = true;
            }
            DecodedOp::Add { .. } => {}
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
            DecodedOp::GetUpval { idx, .. } => {
                if !snap.callee_shared_upvals.contains_key(&(cfid, idx))
                    && !(is_proto_method && !seen_store)
                {
                    return false;
                }
            }
            DecodedOp::GetUpvals { start, count, .. } => {
                for k in 0..count {
                    if !snap.callee_shared_upvals.contains_key(&(cfid, start + k))
                        && !(is_proto_method && !seen_store)
                    {
                        return false;
                    }
                }
            }
            DecodedOp::LoadCell { .. } => {}
            DecodedOp::CallProp0 { ic, .. } if !seen_store && !seen_nested_call => {
                if let Some(&IcHint::ProtoJsMethod { fn_id: c2, .. }) =
                    snap.callee_ic_hints.get(&(cfid, ic))
                    && c2 != cfid
                    && is_nested_proto_callee_supported(view, c2, snap)
                {
                    seen_nested_call = true;
                    seen_store = true;
                    has_effect_or_branch = true;
                } else {
                    return false;
                }
            }
            DecodedOp::CallProp1 { ic, .. } if !seen_store && !seen_nested_call => {
                if let Some(&IcHint::ProtoJsMethod { fn_id: c2, .. }) =
                    snap.callee_ic_hints.get(&(cfid, ic))
                    && c2 != cfid
                    && is_nested_proto_callee_supported(view, c2, snap)
                {
                    seen_nested_call = true;
                    // If `c2` itself writes slots, mark `seen_store = true` so outer callee
                    // won't emit speculative `GuardNum`/`GuardObjShape` after the nested call!
                    if nested_proto_callee_has_store(view, c2) {
                        seen_store = true;
                    }
                    has_effect_or_branch = true;
                } else {
                    return false;
                }
            }
            DecodedOp::CallThis1 { callee, this_r, .. } if !seen_store => {
                let dv_get = insts.iter().any(|prev| {
                    matches!(prev.op, DecodedOp::GetById { dst, obj, ic, .. }
                        if dst == callee && obj == this_r
                        && matches!(
                            snap.callee_ic_hints.get(&(cfid, ic)),
                            Some(IcHint::ProtoMethod { builtin_id, .. })
                                if matches!(
                                    *builtin_id,
                                    crate::abi::BID_DATAVIEW_GET_UINT8
                                        | crate::abi::BID_DATAVIEW_GET_UINT16
                                        | crate::abi::BID_DATAVIEW_GET_FLOAT64
                                )
                        ))
                });
                if !dv_get {
                    let preceded_by_cond = insts.iter().any(|prev| {
                        prev.pc < di.pc
                            && matches!(
                                prev.op,
                                DecodedOp::JLess { .. }
                                    | DecodedOp::JLessN { .. }
                                    | DecodedOp::JLeN { .. }
                                    | DecodedOp::JTrue { .. }
                                    | DecodedOp::JFalse { .. }
                            )
                    });
                    if !preceded_by_cond {
                        return false;
                    }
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
                                if matches!(
                                    *builtin_id,
                                    crate::abi::BID_DATAVIEW_SET_UINT8
                                        | crate::abi::BID_DATAVIEW_SET_UINT16
                                )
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
    if !seen_store {
        for di in &insts {
            if let DecodedOp::GetById { ic, .. } = di.op
                && !matches!(
                    snap.callee_ic_hints.get(&(cfid, ic)),
                    Some(
                        IcHint::MonoOwnInline { .. }
                            | IcHint::Poly2OwnInline { .. }
                            | IcHint::MonoOwnOverflow { .. }
                            | IcHint::ProtoMethod { .. }
                    )
                )
            {
                return false;
            }
        }
    }
    true
}
