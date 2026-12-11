//! Bytecode CFG, liveness, register read/write tables, and O(N) pre-filter helpers for `build.rs`.
//!
//! Separated from `build.rs` to keep every source module compact and well under the 1,500-line cap
//! (`rules/RULES.md`).

use crate::hir::BlockId;
use ibex_bc::decode::{DecodedInst, DecodedOp};
use std::collections::BTreeMap;

/// Ultra-fast O(N) pre-check on decoded bytecode BEFORE allocating SSA HIR, liveness bitsets, or
/// capturing live `Pic4` snapshots (`~50×` cheaper rejection on cold glue functions in large bundles
/// like Prettier's 550+ functions).
///
/// Returns `true` if the function is plausibly profitable for SSA compilation, `false` to decline
/// immediately with zero heap churn.
pub(crate) fn quick_profitability_precheck(insts: &[DecodedInst]) -> bool {
    if insts.is_empty() {
        return false;
    }
    let mut has_back_branch = false;
    let mut pre_compute_ops = 0usize;
    let mut pre_mem_ops = 0usize;
    let mut pre_call_ops = 0usize;
    let mut pre_unsupported_ops = 0usize;
    for di in insts {
        if let Some(target) = branch_target(&di.op)
            && target <= di.pc
        {
            has_back_branch = true;
        }
        match di.op {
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
            | DecodedOp::BitAnd { .. }
            | DecodedOp::BitAndI8N { .. }
            | DecodedOp::BitAndU16N { .. }
            | DecodedOp::BitOr { .. }
            | DecodedOp::BitXor { .. }
            | DecodedOp::BitNot { .. }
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
            | DecodedOp::IncAndJLessN { .. }
            | DecodedOp::JLess { .. }
            | DecodedOp::JLessN { .. }
            | DecodedOp::JLeN { .. } => pre_compute_ops += 1,
            DecodedOp::CallBuiltin { bid, argc: 2, .. } if bid == crate::abi::C_BID_BIGINT_STEP => {
                pre_compute_ops += 1;
            }
            DecodedOp::GetByVal { .. }
            | DecodedOp::PutByVal { .. }
            | DecodedOp::GetByIdx { .. }
            | DecodedOp::PutByIdx { .. }
            | DecodedOp::NewObjectWithBuffer { .. }
            | DecodedOp::PutOwnBySlot { .. } => pre_mem_ops += 1,
            DecodedOp::Call { argc, .. } if argc <= 8 => pre_call_ops += 1,
            DecodedOp::Call0 { .. }
            | DecodedOp::Call1 { .. }
            | DecodedOp::Call2 { .. }
            | DecodedOp::Call3 { .. }
            | DecodedOp::CallThis0 { .. }
            | DecodedOp::CallThis1 { .. }
            | DecodedOp::CallThis2 { .. }
            | DecodedOp::CallProp0 { .. }
            | DecodedOp::CallProp1 { .. }
            | DecodedOp::CallProp2 { .. } => pre_call_ops += 1,
            DecodedOp::Mov { .. }
            | DecodedOp::LoadConstF64 { .. }
            | DecodedOp::LoadI8 { .. }
            | DecodedOp::LoadI32 { .. }
            | DecodedOp::LoadZero(_)
            | DecodedOp::LoadUndef(_)
            | DecodedOp::LoadNull(_)
            | DecodedOp::LoadTrue(_)
            | DecodedOp::LoadFalse(_)
            | DecodedOp::LoadStr { .. }
            | DecodedOp::LoadThis(_)
            | DecodedOp::LoadGlobal(_)
            | DecodedOp::Eq { .. }
            | DecodedOp::Neq { .. }
            | DecodedOp::StrictEq { .. }
            | DecodedOp::StrictNeq { .. }
            | DecodedOp::TypeOf { .. }
            | DecodedOp::Not { .. }
            | DecodedOp::Jmp { .. }
            | DecodedOp::Jmp32 { .. }
            | DecodedOp::JTrue { .. }
            | DecodedOp::JFalse { .. }
            | DecodedOp::JNullish { .. }
            | DecodedOp::JNotNullish { .. }
            | DecodedOp::JTypeOf { .. }
            | DecodedOp::JStrictEq { .. }
            | DecodedOp::JStrictNeq { .. }
            | DecodedOp::JStrictEqI8 { .. }
            | DecodedOp::JStrictNeqI8 { .. }
            | DecodedOp::GetLength { .. }
            | DecodedOp::GetById { .. }
            | DecodedOp::PutById { .. }
            | DecodedOp::GetGlobalById { .. }
            | DecodedOp::GetUpval { .. }
            | DecodedOp::GetUpvals { .. }
            | DecodedOp::LoadCell { .. }
            | DecodedOp::StoreCell { .. }
            | DecodedOp::NewObject { .. }
            | DecodedOp::RequireObject { .. }
            | DecodedOp::NewArrayWithBuffer { .. }
            | DecodedOp::NewArray { .. }
            | DecodedOp::ArrayPush { .. }
            | DecodedOp::Ret(_)
            | DecodedOp::RetUndef => {}
            _ => pre_unsupported_ops += 1,
        }
    }
    if !has_back_branch {
        // Also allow compact pure-leaf methods (`pre_call_ops == 0`, `pre_unsupported_ops == 0`)
        // with `>= 4` compute/mem ops (e.g. `vBool`, `_link` with `PutByVal >= 2`) so callers like
        // `vObj` and Delaunator `_legalize` can dispatch direct JIT-to-JIT calls instead of C FFI!
        let small_leaf = pre_call_ops == 0 && pre_unsupported_ops == 0 && (pre_compute_ops + pre_mem_ops >= 4 || pre_mem_ops >= 2);
        if !small_leaf {
            return false;
        }
    }
    if has_back_branch && pre_call_ops > 0 && pre_compute_ops + pre_mem_ops < pre_call_ops * 2 {
        return false;
    }
    true
}

/// Fast bytecode pre-check directly on raw function bytes for `driver_jit` before taking a
/// `FeedbackSnapshot::capture_live` (avoids `HashMap` + `Pic4` scan on rejected functions).
#[cfg(feature = "jit")]
pub fn quick_code_precheck(code: &[u8]) -> bool {
    let Ok(insts) = ibex_bc::decode::decode_all(code) else {
        return false;
    };
    quick_profitability_precheck(&insts)
}

pub(crate) fn compute_bc_block_live_in(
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

pub(crate) fn decoded_dst_reg(op: &DecodedOp) -> Option<u8> {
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

pub(crate) fn decoded_reg_rw(op: &DecodedOp, nregs: usize, reads: &mut Vec<u8>, writes: &mut Vec<u8>) {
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

pub(crate) fn branch_target(op: &DecodedOp) -> Option<usize> {
    op.jump_target()
}
