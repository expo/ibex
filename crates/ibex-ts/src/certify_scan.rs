//! AST/TypedIR traversal helpers for `certify.rs` (allocation, call graph, written params,
//! loop buffer scanning, unchecked-index marking, and checked-access verification).
//!
//! @ref LLP 0020.001#21-strictly-scalar--flat-buffer-view-exports-pure-2a-decoupled-from-optimization-tier — certifier IR scans

use std::collections::{BTreeMap, BTreeSet};

use crate::ir::*;
use crate::types::{FnId, Ty};

/// Recognize `iv` (`Some(0)`) or constant non-negative stencil offset `iv + C` / `C + iv` (`Some(C)`).
pub(crate) fn extract_iv_plus_const(e: &Expr, iv: LocalId) -> Option<u32> {
    match &e.kind {
        ExprKind::Local(l) if *l == iv => Some(0),
        ExprKind::Bin {
            op: BinOp::Add,
            left,
            right,
        }
        | ExprKind::I53Bin {
            op: BinOp::Add,
            left,
            right,
            ..
        } => {
            if matches!(left.kind, ExprKind::Local(l) if l == iv) {
                match right.kind {
                    ExprKind::LitI32(c) if (0..=65536).contains(&c) => Some(c as u32),
                    ExprKind::LitU32(c) if c <= 65536 => Some(c),
                    _ => None,
                }
            } else if matches!(right.kind, ExprKind::Local(l) if l == iv) {
                match left.kind {
                    ExprKind::LitI32(c) if (0..=65536).contains(&c) => Some(c as u32),
                    ExprKind::LitU32(c) if c <= 65536 => Some(c),
                    _ => None,
                }
            } else {
                None
            }
        }
        _ => None,
    }
}

pub(crate) fn buf_ty(b: BufRef, local_tys: &[Ty], global_tys: &[Ty]) -> Ty {
    match b {
        BufRef::Local(l) => local_tys[l.0 as usize],
        BufRef::Global(g) => global_tys[g.0 as usize],
    }
}

pub(crate) fn buffers_may_alias(a: Ty, b: Ty) -> bool {
    match (a, b) {
        (Ty::ValueArray(ea), Ty::ValueArray(eb)) => ea == eb,
        (Ty::ValueArray(_), _) | (_, Ty::ValueArray(_)) => false,
        _ => a.is_buffer() && b.is_buffer(),
    }
}

pub(crate) fn expr_buf_ref(e: &Expr) -> Option<BufRef> {
    match e.kind {
        ExprKind::Local(l) => Some(BufRef::Local(l)),
        ExprKind::Global(g) => Some(BufRef::Global(g)),
        _ => None,
    }
}

pub(crate) fn scan_stmts_alloc_calls(stmts: &[Stmt], alloc: &mut bool, calls: &mut Vec<FnId>) {
    for s in stmts {
        match s {
            Stmt::Let { init, .. } | Stmt::Assign { value: init, .. } | Stmt::ExprStmt { expr: init, .. } => {
                scan_expr_alloc_calls(init, alloc, calls);
            }
            Stmt::IndexAssign {
                buf, index, value, ..
            } => {
                scan_expr_alloc_calls(buf, alloc, calls);
                scan_expr_alloc_calls(index, alloc, calls);
                scan_expr_alloc_calls(value, alloc, calls);
            }
            Stmt::BinaryWrite { buf, offset, value, .. }
            | Stmt::SimdStore { buf, index: offset, value, .. }
            | Stmt::Sha256CompressBlock { state: buf, src: value, offset, .. } => {
                scan_expr_alloc_calls(buf, alloc, calls);
                scan_expr_alloc_calls(offset, alloc, calls);
                scan_expr_alloc_calls(value, alloc, calls);
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                scan_expr_alloc_calls(cond, alloc, calls);
                scan_stmts_alloc_calls(then_body, alloc, calls);
                scan_stmts_alloc_calls(else_body, alloc, calls);
            }
            Stmt::While { cond, body, .. } => {
                scan_expr_alloc_calls(cond, alloc, calls);
                scan_stmts_alloc_calls(body, alloc, calls);
            }
            Stmt::ForCounted(cf) => {
                scan_expr_alloc_calls(&cf.init, alloc, calls);
                scan_expr_alloc_calls(&cf.limit, alloc, calls);
                scan_stmts_alloc_calls(&cf.body, alloc, calls);
            }
            Stmt::SwitchUnion {
                arms, default_body, ..
            } => {
                for a in arms {
                    scan_stmts_alloc_calls(&a.body, alloc, calls);
                }
                scan_stmts_alloc_calls(default_body, alloc, calls);
            }
            Stmt::SwitchInt {
                scrutinee,
                arms,
                default_body,
                ..
            } => {
                scan_expr_alloc_calls(scrutinee, alloc, calls);
                for (_, b) in arms {
                    scan_stmts_alloc_calls(b, alloc, calls);
                }
                scan_stmts_alloc_calls(default_body, alloc, calls);
            }
            Stmt::Return { value: Some(v), .. } | Stmt::Fail { code: v, .. } => {
                scan_expr_alloc_calls(v, alloc, calls);
            }
            Stmt::Print { args, .. } => {
                for a in args {
                    scan_expr_alloc_calls(a, alloc, calls);
                }
            }
            Stmt::Contract { cond, .. } => {
                scan_expr_alloc_calls(cond, alloc, calls);
            }
            Stmt::Return { value: None, .. }
            | Stmt::Break { .. }
            | Stmt::Continue { .. } => {}
        }
    }
}

pub(crate) fn scan_expr_alloc_calls(e: &Expr, alloc: &mut bool, calls: &mut Vec<FnId>) {
    match &e.kind {
        ExprKind::NewTypedArray {
            len,
            stack_promoted,
            ..
        } => {
            if !*stack_promoted {
                *alloc = true;
            }
            scan_expr_alloc_calls(len, alloc, calls);
        }
        ExprKind::FixedArrayLit { elems, .. } => {
            for a in elems {
                scan_expr_alloc_calls(a, alloc, calls);
            }
        }
        ExprKind::FixedArrayRepeat { fill, .. } => scan_expr_alloc_calls(fill, alloc, calls),
        ExprKind::FixedArrayInit { body, .. } => scan_expr_alloc_calls(body, alloc, calls),
        ExprKind::FixedArrayWith { base, index, value, .. } => {
            scan_expr_alloc_calls(base, alloc, calls);
            scan_expr_alloc_calls(index, alloc, calls);
            scan_expr_alloc_calls(value, alloc, calls);
        }
        ExprKind::NewValueArray { initial_cap, .. } => {
            *alloc = true;
            scan_expr_alloc_calls(initial_cap, alloc, calls);
        }
        ExprKind::ValueArrayPush { arr, value } => {
            *alloc = true;
            scan_expr_alloc_calls(arr, alloc, calls);
            scan_expr_alloc_calls(value, alloc, calls);
        }
        ExprKind::Call { callee, args } => {
            calls.push(*callee);
            for a in args {
                scan_expr_alloc_calls(a, alloc, calls);
            }
        }
        ExprKind::CallParam { args, .. } => {
            for a in args {
                scan_expr_alloc_calls(a, alloc, calls);
            }
        }
        ExprKind::Bin { left, right, .. }
        | ExprKind::IntDiv { left, right, .. }
        | ExprKind::I53Bin { left, right, .. }
        | ExprKind::Wrap64Bin { left, right, .. } => {
            scan_expr_alloc_calls(left, alloc, calls);
            scan_expr_alloc_calls(right, alloc, calls);
        }
        ExprKind::Bit64Un { arg, .. } => scan_expr_alloc_calls(arg, alloc, calls),
        ExprKind::FloatBits { args, .. } => {
            for a in args {
                scan_expr_alloc_calls(a, alloc, calls);
            }
        }
        ExprKind::Un { arg, .. }
        | ExprKind::Cast { arg, .. }
        | ExprKind::FieldGet { base: arg, .. }
        | ExprKind::UnionTag { base: arg, .. }
        | ExprKind::UnionFieldGet { base: arg, .. }
        | ExprKind::LengthGet { buf: arg }
        | ExprKind::OpenSlab { bytes: arg, .. }
        | ExprKind::ValueArrayPop { arr: arg }
        | ExprKind::ValueArrayClear { arr: arg }
        | ExprKind::Old(arg)
        | ExprKind::RangedCheck { expr: arg, .. } => scan_expr_alloc_calls(arg, alloc, calls),
        ExprKind::Math { args, .. }
        | ExprKind::StrOp { args, .. }
        | ExprKind::StructLit { fields: args, .. }
        | ExprKind::UnionLit { fields: args, .. } => {
            for a in args {
                scan_expr_alloc_calls(a, alloc, calls);
            }
        }
        ExprKind::StrSlice { base, start, end, .. }
        | ExprKind::Subarray {
            base, start, end, ..
        }
        | ExprKind::Clamp {
            val: base,
            lo: start,
            hi: end,
            ..
        }
        | ExprKind::Quantifier {
            lo: base,
            hi: start,
            body: end,
            ..
        } => {
            scan_expr_alloc_calls(base, alloc, calls);
            scan_expr_alloc_calls(start, alloc, calls);
            scan_expr_alloc_calls(end, alloc, calls);
        }
        ExprKind::BinaryRead { buf, offset, .. }
        | ExprKind::SimdLoad { buf, index: offset, .. } => {
            scan_expr_alloc_calls(buf, alloc, calls);
            scan_expr_alloc_calls(offset, alloc, calls);
        }
        ExprKind::SimdOp { args, .. } => {
            for a in args {
                scan_expr_alloc_calls(a, alloc, calls);
            }
        }
        ExprKind::BufFormatWrite {
            buf, offset, value, ..
        }
        | ExprKind::ParseF64 {
            buf,
            start: offset,
            end: value,
            ..
        } => {
            scan_expr_alloc_calls(buf, alloc, calls);
            scan_expr_alloc_calls(offset, alloc, calls);
            scan_expr_alloc_calls(value, alloc, calls);
        }
        ExprKind::Ternary {
            cond,
            then_expr,
            else_expr,
        } => {
            scan_expr_alloc_calls(cond, alloc, calls);
            scan_expr_alloc_calls(then_expr, alloc, calls);
            scan_expr_alloc_calls(else_expr, alloc, calls);
        }
        ExprKind::IndexGet { buf, index, .. }
        | ExprKind::SlabAtField {
            slab: buf, index, ..
        }
        | ExprKind::SlabRowRev {
            slab: buf, index, ..
        } => {
            scan_expr_alloc_calls(buf, alloc, calls);
            scan_expr_alloc_calls(index, alloc, calls);
        }
        ExprKind::LitF64(_)
        | ExprKind::LitI32(_)
        | ExprKind::LitU32(_)
        | ExprKind::LitI53(_)
        | ExprKind::LitI64(_)
        | ExprKind::LitU64(_)
        | ExprKind::LitBool(_)
        | ExprKind::Local(_)
        | ExprKind::Global(_)
        | ExprKind::BytesLit(_)
        | ExprKind::ConstTable(_)
        | ExprKind::ComptimeTable { .. }
        | ExprKind::FnRef(_) | ExprKind::Closure { .. }
        | ExprKind::ResultVal => {}
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn scan_loop_body(
    stmts: &[Stmt],
    iv: LocalId,
    mutated_locals: &mut BTreeSet<LocalId>,
    declared_in_loop: &mut BTreeSet<LocalId>,
    pushed_bufs: &mut BTreeSet<BufRef>,
    read_bufs: &mut BTreeSet<BufRef>,
    written_bufs: &mut BTreeSet<BufRef>,
    iv_indexed_bufs: &mut BTreeMap<BufRef, u32>,
    non_iv_indexed: &mut bool,
) {
    for s in stmts {
        match s {
            Stmt::Let { local, init, .. } => {
                declared_in_loop.insert(*local);
                scan_loop_expr(
                    init,
                    iv,
                    pushed_bufs,
                    read_bufs,
                    written_bufs,
                    iv_indexed_bufs,
                    non_iv_indexed,
                );
            }
            Stmt::Assign { local, value, .. } => {
                mutated_locals.insert(*local);
                scan_loop_expr(
                    value,
                    iv,
                    pushed_bufs,
                    read_bufs,
                    written_bufs,
                    iv_indexed_bufs,
                    non_iv_indexed,
                );
            }
            Stmt::IndexAssign {
                buf, index, value, ..
            } => {
                if let Some(bref) = expr_buf_ref(buf) {
                    written_bufs.insert(bref);
                    if let Some(off) = extract_iv_plus_const(index, iv) {
                        let entry = iv_indexed_bufs.entry(bref).or_insert(0);
                        if off > *entry {
                            *entry = off;
                        }
                    } else {
                        *non_iv_indexed = true;
                    }
                } else {
                    *non_iv_indexed = true;
                }
                scan_loop_expr(index, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
                scan_loop_expr(value, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
            }
            Stmt::SimdStore { kind, buf, index, value, .. } => {
                if let Some(bref) = expr_buf_ref(buf) {
                    written_bufs.insert(bref);
                    if let Some(off) = extract_iv_plus_const(index, iv) {
                        let need = off.saturating_add(kind.lanes().saturating_sub(1));
                        let entry = iv_indexed_bufs.entry(bref).or_insert(0);
                        if need > *entry {
                            *entry = need;
                        }
                    } else {
                        *non_iv_indexed = true;
                    }
                } else {
                    *non_iv_indexed = true;
                }
                scan_loop_expr(index, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
                scan_loop_expr(value, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
            }
            Stmt::Sha256CompressBlock { state, src, offset, .. } => {
                if let Some(b) = expr_buf_ref(state) { written_bufs.insert(b); read_bufs.insert(b); }
                if let Some(b) = expr_buf_ref(src) { read_bufs.insert(b); }
                *non_iv_indexed = true;
                scan_loop_expr(offset, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
            }
            Stmt::BinaryWrite {
                buf, offset, value, ..
            } => {
                if let Some(bref) = expr_buf_ref(buf) {
                    written_bufs.insert(bref);
                }
                *non_iv_indexed = true;
                scan_loop_expr(offset, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
                scan_loop_expr(value, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                scan_loop_expr(cond, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
                scan_loop_body(
                    then_body,
                    iv,
                    mutated_locals,
                    declared_in_loop,
                    pushed_bufs,
                    read_bufs,
                    written_bufs,
                    iv_indexed_bufs,
                    non_iv_indexed,
                );
                scan_loop_body(
                    else_body,
                    iv,
                    mutated_locals,
                    declared_in_loop,
                    pushed_bufs,
                    read_bufs,
                    written_bufs,
                    iv_indexed_bufs,
                    non_iv_indexed,
                );
            }
            Stmt::While { cond, body, .. } => {
                scan_loop_expr(cond, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
                scan_loop_body(
                    body,
                    iv,
                    mutated_locals,
                    declared_in_loop,
                    pushed_bufs,
                    read_bufs,
                    written_bufs,
                    iv_indexed_bufs,
                    non_iv_indexed,
                );
            }
            Stmt::ForCounted(inner) => {
                scan_loop_expr(&inner.init, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
                scan_loop_expr(&inner.limit, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
                scan_loop_body(
                    &inner.body,
                    iv,
                    mutated_locals,
                    declared_in_loop,
                    pushed_bufs,
                    read_bufs,
                    written_bufs,
                    iv_indexed_bufs,
                    non_iv_indexed,
                );
            }
            Stmt::SwitchUnion {
                arms, default_body, ..
            } => {
                for a in arms {
                    scan_loop_body(
                        &a.body,
                        iv,
                        mutated_locals,
                        declared_in_loop,
                        pushed_bufs,
                        read_bufs,
                        written_bufs,
                        iv_indexed_bufs,
                        non_iv_indexed,
                    );
                }
                scan_loop_body(
                    default_body,
                    iv,
                    mutated_locals,
                    declared_in_loop,
                    pushed_bufs,
                    read_bufs,
                    written_bufs,
                    iv_indexed_bufs,
                    non_iv_indexed,
                );
            }
            Stmt::SwitchInt {
                scrutinee,
                arms,
                default_body,
                ..
            } => {
                scan_loop_expr(scrutinee, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
                for (_, b) in arms {
                    scan_loop_body(
                        b,
                        iv,
                        mutated_locals,
                        declared_in_loop,
                        pushed_bufs,
                        read_bufs,
                        written_bufs,
                        iv_indexed_bufs,
                        non_iv_indexed,
                    );
                }
                scan_loop_body(
                    default_body,
                    iv,
                    mutated_locals,
                    declared_in_loop,
                    pushed_bufs,
                    read_bufs,
                    written_bufs,
                    iv_indexed_bufs,
                    non_iv_indexed,
                );
            }
            Stmt::Return { value: Some(e), .. }
            | Stmt::ExprStmt { expr: e, .. }
            | Stmt::Fail { code: e, .. } => {
                scan_loop_expr(e, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
            }
            Stmt::Print { args, .. } => {
                for a in args {
                    scan_loop_expr(a, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
                }
            }
            Stmt::Return { value: None, .. }
            | Stmt::Break { .. }
            | Stmt::Continue { .. }
            | Stmt::Contract { .. } => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn scan_loop_expr(
    e: &Expr,
    iv: LocalId,
    pushed_bufs: &mut BTreeSet<BufRef>,
    read_bufs: &mut BTreeSet<BufRef>,
    written_bufs: &mut BTreeSet<BufRef>,
    iv_indexed_bufs: &mut BTreeMap<BufRef, u32>,
    non_iv_indexed: &mut bool,
) {
    match &e.kind {
        ExprKind::IndexGet { buf, index, .. }
        | ExprKind::SlabAtField {
            slab: buf, index, ..
        }
        | ExprKind::SlabRowRev {
            slab: buf, index, ..
        } => {
            if !matches!(buf.ty, Ty::FixedArray(_, _)) {
                if let Some(bref) = expr_buf_ref(buf) {
                    read_bufs.insert(bref);
                    if let Some(off) = extract_iv_plus_const(index, iv) {
                        let entry = iv_indexed_bufs.entry(bref).or_insert(0);
                        if off > *entry {
                            *entry = off;
                        }
                    } else {
                        *non_iv_indexed = true;
                    }
                } else {
                    *non_iv_indexed = true;
                }
            } else {
                *non_iv_indexed = true;
            }
            scan_loop_expr(index, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
        }
        ExprKind::ValueArrayPush { arr, value } => {
            if let Some(bref) = expr_buf_ref(arr) {
                pushed_bufs.insert(bref);
            }
            scan_loop_expr(value, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
        }
        ExprKind::ValueArrayPop { arr } | ExprKind::ValueArrayClear { arr } => {
            if let Some(bref) = expr_buf_ref(arr) {
                pushed_bufs.insert(bref);
            }
            scan_loop_expr(arr, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
        }
        ExprKind::Bin { left, right, .. }
        | ExprKind::IntDiv { left, right, .. }
        | ExprKind::I53Bin { left, right, .. }
        | ExprKind::Wrap64Bin { left, right, .. } => {
            scan_loop_expr(left, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
            scan_loop_expr(right, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
        }
        ExprKind::Un { arg, .. }
        | ExprKind::Bit64Un { arg, .. }
        | ExprKind::Cast { arg, .. }
        | ExprKind::FieldGet { base: arg, .. }
        | ExprKind::UnionTag { base: arg, .. }
        | ExprKind::UnionFieldGet { base: arg, .. }
        | ExprKind::LengthGet { buf: arg }
        | ExprKind::OpenSlab { bytes: arg, .. }
        | ExprKind::NewTypedArray { len: arg, .. }
        | ExprKind::NewValueArray { initial_cap: arg, .. }
        | ExprKind::FixedArrayRepeat { fill: arg, .. }
        | ExprKind::FixedArrayInit { body: arg, .. }
        | ExprKind::Old(arg)
        | ExprKind::RangedCheck { expr: arg, .. } => {
            scan_loop_expr(arg, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed)
        }
        ExprKind::FixedArrayWith { base, index, value, .. } => {
            scan_loop_expr(base, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
            scan_loop_expr(index, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
            scan_loop_expr(value, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
        }
        ExprKind::Call { args, .. }
        | ExprKind::CallParam { args, .. }
        | ExprKind::Closure { captures: args, .. }
        | ExprKind::Math { args, .. }
        | ExprKind::FloatBits { args, .. }
        | ExprKind::StrOp { args, .. }
        | ExprKind::StructLit { fields: args, .. }
        | ExprKind::UnionLit { fields: args, .. }
        | ExprKind::FixedArrayLit { elems: args, .. } => {
            for a in args {
                if let Some(bref) = expr_buf_ref(a) {
                    read_bufs.insert(bref);
                    if matches!(a.ty, Ty::ValueArray(_)) {
                        pushed_bufs.insert(bref);
                    }
                }
                scan_loop_expr(a, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
            }
        }
        ExprKind::StrSlice { base, start, end, .. }
        | ExprKind::Subarray {
            base, start, end, ..
        }
        | ExprKind::Clamp {
            val: base,
            lo: start,
            hi: end,
            ..
        } => {
            if let Some(bref) = expr_buf_ref(base) {
                read_bufs.insert(bref);
            }
            scan_loop_expr(base, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
            scan_loop_expr(start, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
            scan_loop_expr(end, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
        }
        ExprKind::BinaryRead { buf, offset, .. } => {
            if let Some(bref) = expr_buf_ref(buf) {
                read_bufs.insert(bref);
            }
            *non_iv_indexed = true;
            scan_loop_expr(offset, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
        }
        ExprKind::SimdLoad { kind, buf, index, .. } => {
            if let Some(bref) = expr_buf_ref(buf) {
                read_bufs.insert(bref);
                if let Some(off) = extract_iv_plus_const(index, iv) {
                    let need = off.saturating_add(kind.lanes().saturating_sub(1));
                    let entry = iv_indexed_bufs.entry(bref).or_insert(0);
                    if need > *entry {
                        *entry = need;
                    }
                } else {
                    *non_iv_indexed = true;
                }
            } else {
                *non_iv_indexed = true;
            }
            scan_loop_expr(index, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
        }
        ExprKind::SimdOp { args, .. } => {
            for a in args {
                scan_loop_expr(a, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
            }
        }
        ExprKind::ParseF64 {
            buf, start, end, ..
        } => {
            if let Some(bref) = expr_buf_ref(buf) {
                read_bufs.insert(bref);
            }
            *non_iv_indexed = true;
            scan_loop_expr(start, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
            scan_loop_expr(end, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
        }
        ExprKind::BufFormatWrite {
            kind,
            buf,
            offset,
            value,
            ..
        } => {
            if let Some(bref) = expr_buf_ref(buf) {
                written_bufs.insert(bref);
            }
            if matches!(kind, crate::ir::BufFormatKind::Bytes | crate::ir::BufFormatKind::JsonStr)
                && let Some(bref) = expr_buf_ref(value)
            {
                read_bufs.insert(bref);
            }
            *non_iv_indexed = true;
            scan_loop_expr(offset, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
            scan_loop_expr(value, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
        }
        ExprKind::Ternary { cond, then_expr, else_expr }
        | ExprKind::Quantifier { lo: cond, hi: then_expr, body: else_expr, .. } => {
            scan_loop_expr(cond, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
            scan_loop_expr(then_expr, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
            scan_loop_expr(else_expr, iv, pushed_bufs, read_bufs, written_bufs, iv_indexed_bufs, non_iv_indexed);
        }
        ExprKind::LitF64(_) | ExprKind::LitI32(_) | ExprKind::LitU32(_) | ExprKind::LitI53(_)
        | ExprKind::LitI64(_) | ExprKind::LitU64(_) | ExprKind::LitBool(_) | ExprKind::Local(_)
        | ExprKind::Global(_) | ExprKind::BytesLit(_) | ExprKind::ConstTable(_) | ExprKind::ComptimeTable { .. }
        | ExprKind::FnRef(_) | ExprKind::ResultVal => {}
    }
}


pub(crate) use crate::certify_out::check_out_param_reads;
pub(crate) use crate::certify_scan_mut::{
    has_any_checked_indexing_stmts, loop_body_has_non_hoisted_buf_use, mark_unchecked_in_stmts,
    scan_stmts_written_params,
};
