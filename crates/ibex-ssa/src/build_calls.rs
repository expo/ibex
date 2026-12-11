//! Split call / Math specialization / builtin lowering helpers for `build.rs`
//! (`build_calls.rs`), keeping `build.rs` comfortably under the 1,500-line structural cap
//! (`rules/RULES.md`).

use crate::abi::{BID_MATH_IMUL, BID_MATH_MAX, BID_MATH_MIN, BID_MATH_POW};
use crate::hir::{BlockId, HirFunction, HirOp, IntBinOp, NumBinOp, Repr, ValId, ValueType};
use crate::snapshot::{FeedbackSnapshot, IcHint};
use ibex_bc::format::ModuleView;

pub(crate) fn ensure_tagged(hir: &mut HirFunction, bb: BlockId, pc: u32, v: ValId) -> ValId {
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

pub(crate) fn unbox_f64(
    hir: &mut HirFunction,
    bb: BlockId,
    pc: u32,
    v: ValId,
    deopt: u32,
) -> ValId {
    match hir.val_ty(v).repr {
        Repr::F64 => v,
        Repr::I32 | Repr::Bool => hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::I32ToF64(v)),
        _ => {
            if let HirOp::BoxBool(b) = hir.inst(v).op {
                return hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::I32ToF64(b));
            }
            let tv = ensure_tagged(hir, bb, pc, v);
            hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::GuardNum { val: tv, deopt })
        }
    }
}

pub(crate) fn unbox_i32(
    hir: &mut HirFunction,
    bb: BlockId,
    pc: u32,
    v: ValId,
    deopt: u32,
) -> ValId {
    match hir.val_ty(v).repr {
        Repr::I32 => v,
        Repr::F64 => hir.emit(bb, pc, ValueType::UNBOXED_I32, HirOp::F64ToI32(v)),
        _ => {
            let f = unbox_f64(hir, bb, pc, v, deopt);
            hir.emit(bb, pc, ValueType::UNBOXED_I32, HirOp::F64ToI32(f))
        }
    }
}

/// Emit `GuardProtoEpoch` or `GuardObjShape + LoadObjSlot + GuardNativeFn` for an IC hint
/// pointing to a known `Math.*` native function.
pub(crate) fn emit_math_ic_guard(
    hir: &mut HirFunction,
    bb: BlockId,
    pc: u32,
    obj_val: ValId,
    hint: &IcHint,
    expected_bid: u32,
    deopt: u32,
) -> bool {
    match *hint {
        IcHint::ProtoMethod {
            proto_mutation_epoch,
            builtin_id,
        } if builtin_id == expected_bid => {
            hir.emit(
                bb,
                pc,
                ValueType::VOID,
                HirOp::GuardProtoEpoch {
                    expected: proto_mutation_epoch,
                    deopt,
                },
            );
            true
        }
        IcHint::OwnNativeFn {
            shape_id,
            slot,
            is_overflow,
            builtin_id,
        } if builtin_id == expected_bid => {
            let to = ensure_tagged(hir, bb, pc, obj_val);
            let g = hir.emit(
                bb,
                pc,
                ValueType {
                    shape_id,
                    ..ValueType::TAGGED_OBJECT
                },
                HirOp::GuardObjShape {
                    val: to,
                    shape_id,
                    min_inline_cap: if is_overflow { 0 } else { slot + 1 },
                    deopt,
                },
            );
            let nf = if is_overflow {
                hir.emit(
                    bb,
                    pc,
                    ValueType::ANY_TAGGED,
                    HirOp::LoadObjOverflowSlot {
                        obj: g,
                        ov_slot: slot,
                        deopt,
                    },
                )
            } else {
                hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::LoadObjSlot { obj: g, slot })
            };
            hir.emit(
                bb,
                pc,
                ValueType::VOID,
                HirOp::GuardNativeFn {
                    val: nf,
                    builtin_id,
                    deopt,
                },
            );
            true
        }
        _ => false,
    }
}

/// Lower `DecodedOp::GetLength` with optional TypedArray / PackedArray specialization.
#[allow(clippy::too_many_arguments)]
pub(crate) fn lower_get_length(
    hir: &mut HirFunction,
    bb: BlockId,
    pc: u32,
    to: ValId,
    ta_kind: Option<u8>,
    packed_arr_kind: Option<u8>,
    specialize_typed_loops: bool,
    despec: bool,
    deopt: u32,
) -> ValId {
    if specialize_typed_loops && !despec {
        if let Some(kind) = ta_kind {
            let gta = hir.emit(bb, pc, ValueType::TAGGED_OBJECT, HirOp::GuardTypedArray { val: to, kind, deopt });
            let l32 = hir.emit(bb, pc, ValueType::i32_range(0, i32::MAX), HirOp::ArrOrTaLen(gta));
            return hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::I32ToF64(l32));
        }
        if let Some(ek) = packed_arr_kind {
            let ga = if ek == 0 {
                hir.emit(bb, pc, ValueType::TAGGED_OBJECT, HirOp::GuardPackedDoubleArr { val: to, deopt })
            } else {
                hir.emit(bb, pc, ValueType::TAGGED_OBJECT, HirOp::GuardPackedValuesArr { val: to, deopt })
            };
            let l32 = hir.emit(bb, pc, ValueType::i32_range(0, i32::MAX), HirOp::ArrOrTaLen(ga));
            return hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::I32ToF64(l32));
        }
    }
    hir.emit(bb, pc, ValueType::TAGGED_NUMBER, HirOp::GetLength { obj: to, deopt })
}

/// Lower `DecodedOp::GetByVal` with TypedArray, PackedArray, and ASCII String specialization.
#[allow(clippy::too_many_arguments)]
pub(crate) fn lower_get_by_val(
    hir: &mut HirFunction,
    bb: BlockId,
    pc: u32,
    to: ValId,
    key_val: ValId,
    ta_kind: Option<u8>,
    packed_arr_kind: Option<u8>,
    is_ascii_str: bool,
    specialize_typed_loops: bool,
    specialize_str_char_code: bool,
    despec: bool,
    deopt: u32,
) -> ValId {
    let inferred_ta_kind = ta_kind.or_else(|| {
        if let HirOp::GuardTypedArray { kind, .. } = hir.inst(to).op {
            Some(kind)
        } else {
            None
        }
    });
    if specialize_typed_loops
        && let Some(kind) = inferred_ta_kind
    {
        let gta = hir.emit(bb, pc, ValueType::TAGGED_OBJECT, HirOp::GuardTypedArray { val: to, kind, deopt });
        let idx = unbox_i32(hir, bb, pc, key_val, deopt);
        return hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::LoadTypedArrayElem { ta: gta, idx, kind, deopt });
    }
    if specialize_typed_loops
        && !despec
        && let Some(ek) = packed_arr_kind
    {
        let idx = unbox_i32(hir, bb, pc, key_val, deopt);
        if ek == 0 {
            let ga = hir.emit(bb, pc, ValueType::TAGGED_OBJECT, HirOp::GuardPackedDoubleArr { val: to, deopt });
            return hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::LoadPackedDoubleElem { arr: ga, idx, deopt });
        }
        let ga = hir.emit(bb, pc, ValueType::TAGGED_OBJECT, HirOp::GuardPackedValuesArr { val: to, deopt });
        return hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::LoadPackedValuesElem { arr: ga, idx, deopt });
    }
    if specialize_str_char_code && is_ascii_str && !despec {
        let gs = hir.emit(bb, pc, ValueType::TAGGED_STRING, HirOp::GuardInlineAsciiStr { val: to, deopt });
        let idx = unbox_i32(hir, bb, pc, key_val, deopt);
        let slen = hir.emit(bb, pc, ValueType::i32_range(0, i32::MAX), HirOp::InlineStrLen(gs));
        hir.emit(bb, pc, ValueType::VOID, HirOp::GuardBounds { idx, len: slen, deopt });
        let code = hir.emit(bb, pc, ValueType::i32_range(0, 255), HirOp::InlineStrCharCode { str_val: gs, idx });
        return hir.emit(bb, pc, ValueType::TAGGED_STRING, HirOp::AsciiCodeToStr { code, deopt });
    }
    let tk = ensure_tagged(hir, bb, pc, key_val);
    hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::GetByVal { obj: to, key: tk, deopt })
}

/// Specialize `Call` (`Math.min(a,b,c)` / `Math.max(a,b,c)` / `Math.pow(x, 2)`) when
/// `known_native_fn[callee]` matches a pure scalar math builtin!
#[allow(clippy::too_many_arguments)]
pub(crate) fn try_lower_known_math_call(
    hir: &mut HirFunction,
    bb: BlockId,
    pc: u32,
    tc: ValId,
    known_bid: Option<u32>,
    raw_args: &[ValId],
    deopt: u32,
) -> Option<ValId> {
    let bid = known_bid?;
    match bid {
        BID_MATH_MIN | BID_MATH_MAX if (2..=3).contains(&raw_args.len()) => {
            hir.emit(
                bb,
                pc,
                ValueType::VOID,
                HirOp::GuardNativeFn {
                    val: tc,
                    builtin_id: bid,
                    deopt,
                },
            );
            let mut acc = unbox_f64(hir, bb, pc, raw_args[0], deopt);
            for &arg in &raw_args[1..] {
                let fb = unbox_f64(hir, bb, pc, arg, deopt);
                let op = if bid == BID_MATH_MIN {
                    HirOp::F64Min { a: acc, b: fb }
                } else {
                    HirOp::F64Max { a: acc, b: fb }
                };
                acc = hir.emit(bb, pc, ValueType::UNBOXED_F64, op);
            }
            Some(acc)
        }
        BID_MATH_IMUL if raw_args.len() == 2 => {
            hir.emit(
                bb,
                pc,
                ValueType::VOID,
                HirOp::GuardNativeFn {
                    val: tc,
                    builtin_id: bid,
                    deopt,
                },
            );
            let ia = unbox_i32(hir, bb, pc, raw_args[0], deopt);
            let ib = unbox_i32(hir, bb, pc, raw_args[1], deopt);
            Some(hir.emit(
                bb,
                pc,
                ValueType::UNBOXED_I32,
                HirOp::I32Bin {
                    op: IntBinOp::Mul,
                    a: ia,
                    b: ib,
                },
            ))
        }
        BID_MATH_POW if raw_args.len() == 2 => {
            let is_const_two = matches!(
                hir.inst(raw_args[1]).op,
                HirOp::ConstF64(b) if f64::from_bits(b) == 2.0
            );
            if !is_const_two {
                return None;
            }
            let fa = unbox_f64(hir, bb, pc, raw_args[0], deopt);
            hir.emit(
                bb,
                pc,
                ValueType::VOID,
                HirOp::GuardNativeFn {
                    val: tc,
                    builtin_id: BID_MATH_POW,
                    deopt,
                },
            );
            Some(hir.emit(
                bb,
                pc,
                ValueType::UNBOXED_F64,
                HirOp::F64Bin {
                    op: NumBinOp::Mul,
                    a: fa,
                    b: fa,
                },
            ))
        }
        _ => None,
    }
}

/// Lower `CallProp2` (`obj.atom(a0, a1)`) with `Math.imul`/`Math.min`/`Math.max` + proto leaf inlining.
#[allow(clippy::too_many_arguments)]
pub(crate) fn lower_call_prop2(
    hir: &mut HirFunction,
    view: &ModuleView<'_>,
    snap: &FeedbackSnapshot,
    specialize_math: bool,
    bb: BlockId,
    pc: u32,
    post_pc: u32,
    dst: u8,
    obj_val: ValId,
    a0_val: ValId,
    a1_val: ValId,
    atom: u16,
    ic: u8,
    deopt: u32,
) -> ValId {
    let prop_name = view.string_to_rust(atom as u32);
    if specialize_math
        && let Some(hint) = snap.ic_hints.get(&ic)
    {
        if prop_name.as_deref() == Some("imul")
            && emit_math_ic_guard(hir, bb, pc, obj_val, hint, BID_MATH_IMUL, deopt)
        {
            let ia = unbox_i32(hir, bb, pc, a0_val, deopt);
            let ib = unbox_i32(hir, bb, pc, a1_val, deopt);
            return hir.emit(
                bb,
                pc,
                ValueType::UNBOXED_I32,
                HirOp::I32Bin {
                    op: IntBinOp::Mul,
                    a: ia,
                    b: ib,
                },
            );
        }
        if prop_name.as_deref() == Some("min")
            && emit_math_ic_guard(hir, bb, pc, obj_val, hint, BID_MATH_MIN, deopt)
        {
            let fa = unbox_f64(hir, bb, pc, a0_val, deopt);
            let fb = unbox_f64(hir, bb, pc, a1_val, deopt);
            return hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Min { a: fa, b: fb });
        }
        if prop_name.as_deref() == Some("max")
            && emit_math_ic_guard(hir, bb, pc, obj_val, hint, BID_MATH_MAX, deopt)
        {
            let fa = unbox_f64(hir, bb, pc, a0_val, deopt);
            let fb = unbox_f64(hir, bb, pc, a1_val, deopt);
            return hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Max { a: fa, b: fb });
        }
    }
    if let Some(&IcHint::ProtoJsMethod {
        recv_shape_id,
        proto_mutation_epoch,
        fn_id: callee_fn,
        ..
    }) = snap.ic_hints.get(&ic)
    {
        let to = ensure_tagged(hir, bb, pc, obj_val);
        if let Some(inlined) = crate::build_inline::try_inline_proto_pure_leaf(
            hir,
            view,
            snap,
            bb,
            pc,
            to,
            recv_shape_id,
            proto_mutation_epoch,
            callee_fn,
            &[a0_val, a1_val],
            deopt,
        ) {
            return inlined;
        }
    }
    let to = ensure_tagged(hir, bb, pc, obj_val);
    let va0 = ensure_tagged(hir, bb, pc, a0_val);
    let va1 = ensure_tagged(hir, bb, pc, a1_val);
    hir.emit(
        bb,
        pc,
        ValueType::ANY_TAGGED,
        HirOp::CallProp {
            obj: to,
            atom,
            ic,
            args: vec![va0, va1],
            dst_bc_reg: dst,
            bc_pc: pc,
            post_pc,
            deopt,
        },
    )
}

/// Lower `CallProp1` (`obj.atom(a0)`) with `charCodeAt`, `Array.prototype.push`, `Math.{abs,floor,sqrt}`,
/// and monomorphic prototype leaf inlining!
#[allow(clippy::too_many_arguments)]
pub(crate) fn lower_call_prop1(
    hir: &mut HirFunction,
    view: &ModuleView<'_>,
    snap: &FeedbackSnapshot,
    specialize_str_char_code: bool,
    specialize_math: bool,
    bb: BlockId,
    pc: u32,
    post_pc: u32,
    dst: u8,
    obj_val: ValId,
    a0_val: ValId,
    atom: u16,
    ic: u8,
    deopt: u32,
) -> ValId {
    use crate::abi::{BID_ARRAY_PUSH, BID_MATH_ABS, BID_MATH_FLOOR, BID_MATH_SQRT};
    let prop_name = view.string_to_rust(atom as u32);
    if specialize_str_char_code
        && prop_name.as_deref() == Some("charCodeAt")
        && let Some(&IcHint::StringMethod { proto_mutation_epoch }) = snap.ic_hints.get(&ic)
    {
        hir.emit(
            bb,
            pc,
            ValueType::VOID,
            HirOp::GuardProtoEpoch {
                expected: proto_mutation_epoch,
                deopt,
            },
        );
        let ts = ensure_tagged(hir, bb, pc, obj_val);
        let gs = hir.emit(
            bb,
            pc,
            ValueType::TAGGED_STRING,
            HirOp::GuardInlineAsciiStr { val: ts, deopt },
        );
        let idx = unbox_i32(hir, bb, pc, a0_val, deopt);
        let slen = hir.emit(
            bb,
            pc,
            ValueType::i32_range(0, i32::MAX),
            HirOp::InlineStrLen(gs),
        );
        hir.emit(
            bb,
            pc,
            ValueType::VOID,
            HirOp::GuardBounds {
                idx,
                len: slen,
                deopt,
            },
        );
        return hir.emit(
            bb,
            pc,
            ValueType::i32_range(0, 255),
            HirOp::InlineStrCharCode { str_val: gs, idx },
        );
    }
    if prop_name.as_deref() == Some("push")
        && let Some(&IcHint::ProtoMethod {
            proto_mutation_epoch,
            builtin_id,
        }) = snap.ic_hints.get(&ic)
        && builtin_id == BID_ARRAY_PUSH
    {
        let to = ensure_tagged(hir, bb, pc, obj_val);
        let va0 = ensure_tagged(hir, bb, pc, a0_val);
        return hir.emit(
            bb,
            pc,
            ValueType::TAGGED_NUMBER,
            HirOp::ArrayPushRet {
                arr: to,
                val: va0,
                proto_epoch: proto_mutation_epoch,
                deopt,
            },
        );
    }
    if specialize_math
        && let Some(&IcHint::OwnNativeFn {
            shape_id,
            slot,
            is_overflow,
            builtin_id,
        }) = snap.ic_hints.get(&ic)
        && matches!(builtin_id, BID_MATH_ABS | BID_MATH_FLOOR | BID_MATH_SQRT)
    {
        let to = ensure_tagged(hir, bb, pc, obj_val);
        let g = hir.emit(
            bb,
            pc,
            ValueType {
                shape_id,
                ..ValueType::TAGGED_OBJECT
            },
            HirOp::GuardObjShape {
                val: to,
                shape_id,
                min_inline_cap: if is_overflow { 0 } else { slot + 1 },
                deopt,
            },
        );
        let nf = if is_overflow {
            hir.emit(
                bb,
                pc,
                ValueType::ANY_TAGGED,
                HirOp::LoadObjOverflowSlot {
                    obj: g,
                    ov_slot: slot,
                    deopt,
                },
            )
        } else {
            hir.emit(bb, pc, ValueType::ANY_TAGGED, HirOp::LoadObjSlot { obj: g, slot })
        };
        hir.emit(
            bb,
            pc,
            ValueType::VOID,
            HirOp::GuardNativeFn {
                val: nf,
                builtin_id,
                deopt,
            },
        );
        let fa = unbox_f64(hir, bb, pc, a0_val, deopt);
        let res = match builtin_id {
            BID_MATH_ABS => hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Abs(fa)),
            BID_MATH_FLOOR => hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Floor(fa)),
            _ => hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Sqrt(fa)),
        };
        return hir.emit(bb, pc, ValueType::TAGGED_NUMBER, HirOp::BoxF64(res));
    }
    if specialize_math
        && let Some(&IcHint::ProtoMethod {
            proto_mutation_epoch,
            builtin_id,
        }) = snap.ic_hints.get(&ic)
        && matches!(builtin_id, BID_MATH_ABS | BID_MATH_FLOOR | BID_MATH_SQRT)
    {
        hir.emit(
            bb,
            pc,
            ValueType::VOID,
            HirOp::GuardProtoEpoch {
                expected: proto_mutation_epoch,
                deopt,
            },
        );
        let fa = unbox_f64(hir, bb, pc, a0_val, deopt);
        let res = match builtin_id {
            BID_MATH_ABS => hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Abs(fa)),
            BID_MATH_FLOOR => hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Floor(fa)),
            _ => hir.emit(bb, pc, ValueType::UNBOXED_F64, HirOp::F64Sqrt(fa)),
        };
        return hir.emit(bb, pc, ValueType::TAGGED_NUMBER, HirOp::BoxF64(res));
    }
    if let Some(&IcHint::ProtoJsMethod {
        recv_shape_id,
        proto_mutation_epoch,
        fn_id: callee_fn,
        ..
    }) = snap.ic_hints.get(&ic)
    {
        let to = ensure_tagged(hir, bb, pc, obj_val);
        if let Some(inlined) = crate::build_inline::try_inline_proto_pure_leaf(
            hir,
            view,
            snap,
            bb,
            pc,
            to,
            recv_shape_id,
            proto_mutation_epoch,
            callee_fn,
            &[a0_val],
            deopt,
        ) {
            return inlined;
        }
    }
    let to = ensure_tagged(hir, bb, pc, obj_val);
    let va0 = ensure_tagged(hir, bb, pc, a0_val);
    hir.emit(
        bb,
        pc,
        ValueType::ANY_TAGGED,
        HirOp::CallProp {
            obj: to,
            atom,
            ic,
            args: vec![va0],
            dst_bc_reg: dst,
            bc_pc: pc,
            post_pc,
            deopt,
        },
    )
}

/// Check whether `GetById(dst, obj, "charCodeAt")` at `di_idx` in `block_insts` is paired with a
/// `CallThis1(_, dst, obj, _)` before `dst` or `obj` is modified, `dst` is dead after the call,
/// and all intervening ops are pure/read-only (so `GetById` can be elided into `GuardProtoEpoch` +
/// `GuardInlineAsciiStr`).
pub(crate) fn is_paired_pure_char_code_at(
    block_insts: &[ibex_bc::decode::DecodedInst],
    di_idx: usize,
    dst: u8,
    obj: u8,
    nregs: usize,
    pc_to_bb: &std::collections::BTreeMap<usize, BlockId>,
    bc_live_in: &[Vec<bool>],
) -> bool {
    use ibex_bc::decode::DecodedOp;
    let mut reads = Vec::new();
    let mut writes = Vec::new();
    let mut call_idx_opt = None;
    for (off, later) in block_insts[di_idx + 1..].iter().enumerate() {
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
            return false;
        }
    }
    let Some(call_idx) = call_idx_opt else {
        return false;
    };
    let mut overwritten_after = false;
    for later in &block_insts[call_idx + 1..] {
        reads.clear();
        writes.clear();
        crate::build_cfg::decoded_reg_rw(&later.op, nregs, &mut reads, &mut writes);
        if reads.contains(&dst) {
            return false;
        }
        if writes.contains(&dst) {
            overwritten_after = true;
            break;
        }
    }
    if !overwritten_after && let Some(last) = block_insts.last() {
        let nxt = last.pc + last.len;
        if let Some(t) = crate::build_cfg::branch_target(&last.op)
            && let Some(&tb) = pc_to_bb.get(&t)
            && bc_live_in[tb.0 as usize][dst as usize]
        {
            return false;
        }
        if !matches!(
            last.op,
            DecodedOp::Jmp { .. }
                | DecodedOp::Jmp32 { .. }
                | DecodedOp::Ret(_)
                | DecodedOp::RetUndef
                | DecodedOp::Throw(_)
                | DecodedOp::ThrowError { .. }
        ) && let Some(&fb) = pc_to_bb.get(&nxt)
            && bc_live_in[fb.0 as usize][dst as usize]
        {
            return false;
        }
    }
    block_insts[di_idx + 1..call_idx].iter().all(|m| {
        matches!(
            m.op,
            DecodedOp::Mov { .. }
                | DecodedOp::LoadI8 { .. }
                | DecodedOp::LoadI32 { .. }
                | DecodedOp::LoadZero(_)
                | DecodedOp::LoadConstF64 { .. }
                | DecodedOp::LoadCell { .. }
                | DecodedOp::Add { .. }
                | DecodedOp::AddN { .. }
                | DecodedOp::AddI8N { .. }
                | DecodedOp::Sub { .. }
                | DecodedOp::SubN { .. }
        )
    })
}
