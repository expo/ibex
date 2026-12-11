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
    let mut pre_helper_ops = 0usize;
    let mut pre_unsupported_ops = 0usize;
    let mut num_branches = 0usize;
    for di in insts {
        if let Some(target) = branch_target(&di.op) {
            num_branches += 1;
            if target <= di.pc {
                has_back_branch = true;
            }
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
            DecodedOp::CallBuiltin { bid, argc: 1, .. } if bid == crate::abi::C_BID_IS_FAST_ARRAY => {}
            DecodedOp::IterOpen { .. } | DecodedOp::IterNext { .. } | DecodedOp::IterClose { .. } => {
                pre_mem_ops += 1;
            }
            DecodedOp::GetByVal { .. }
            | DecodedOp::PutByVal { .. }
            | DecodedOp::GetByIdx { .. }
            | DecodedOp::PutByIdx { .. }
            | DecodedOp::NewObjectWithBuffer { .. }
            | DecodedOp::NewArrayWithBuffer { .. }
            | DecodedOp::PutOwnBySlot { .. } => pre_mem_ops += 1,
            DecodedOp::NewClosure { .. }
            | DecodedOp::NewClosure1 { .. }
            | DecodedOp::SetClosureUpval { .. } => pre_helper_ops += 1,
            DecodedOp::NewCell { .. } | DecodedOp::DefineOwn { .. } => pre_helper_ops += 1,
            DecodedOp::CallBuiltin { bid, argc, .. }
                if argc <= 8 && crate::abi::is_frame_independent_jit_builtin(bid) =>
            {
                pre_helper_ops += 1;
            }
            DecodedOp::Call { argc, .. } | DecodedOp::Construct { argc, .. } if argc <= 64 => pre_call_ops += 1,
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
            | DecodedOp::NewObject { .. }
            | DecodedOp::NewArray { .. }
            | DecodedOp::ArrayPush { .. }
            | DecodedOp::StoreCell { .. } => pre_helper_ops += 1,
            DecodedOp::InstanceOf { .. }
            | DecodedOp::In { .. }
            | DecodedOp::GetUpval { .. }
            | DecodedOp::GetUpvals { .. }
            | DecodedOp::LoadCell { .. }
            | DecodedOp::RequireObject { .. }
            | DecodedOp::Ret(_)
            | DecodedOp::RetUndef => {}
            _ => pre_unsupported_ops += 1,
        }
    }
    if !has_back_branch {
        // Straight-line functions without loops ONLY beat `dispatch.c` when they do genuine
        // numeric/bitwise/TypedArray compute (e.g. `orient2d`, `_hashKey`, `_addTriangle`, `_link`,
        // `inCircle`, `pseudoAngle`, `intersects`, `contains`, `calcBM25Score`, `vNum`/`vStr`/`vBool`).
        // Pure object-literal factories (`NewObjectWithBuffer + PutOwnBySlot` with 0 arithmetic, like
        // Prettier `D2`/`kt3`/`O3`, React `ReactElement`/`createFormatContext`, GraphQL `addPath`/
        // `buildResolveInfo`) spend ~0.1-0.3ms compiling + lose on prologue/root-stack setup vs
        // `dispatch.c`! Keep straight-line compilation strictly to compute/TA-heavy leaves.
        let mut pre_ta_or_idx_ops = 0usize;
        for di in insts {
            if matches!(
                di.op,
                DecodedOp::GetByVal { .. } | DecodedOp::PutByVal { .. }
            ) {
                pre_ta_or_idx_ops += 1;
            }
        }
        let small_leaf = pre_unsupported_ops == 0
            && ((pre_call_ops == 0 && (pre_compute_ops >= 2 || pre_ta_or_idx_ops >= 2 || (insts.len() <= 24 && pre_compute_ops >= 1)))
                || (insts.len() <= 64
                    && pre_call_ops <= 3
                    && pre_compute_ops + pre_ta_or_idx_ops >= pre_call_ops * 2
                    && pre_compute_ops + pre_ta_or_idx_ops >= 4));
        if !small_leaf {
            return false;
        }
    }
    // Reject giant low-compute switch/AST dispatchers BEFORE `capture_live` + `build_hir`!
    // Mirrors `is_hir_worth_compiling` so we don't allocate 100s of SSA blocks just to decline!
    if num_branches > 64 && pre_compute_ops < 20 {
        return false;
    }
    if insts.len() > 350 && pre_compute_ops < 12 {
        return false;
    }
    if pre_helper_ops > 24 && pre_compute_ops * 4 < pre_helper_ops {
        return false;
    }
    if has_back_branch && pre_call_ops > 0 && pre_compute_ops + pre_mem_ops < pre_call_ops * 2 {
        // Still allow small/medium loopy functions (`<= 120` insts, e.g. RBush `search`, `multiSelect`,
        // `MiniSearch.createPath`) where post-SSA leaf/CFG inlining & `ArrayPushRet` turn `Call`s into
        // pure native loops, OR functions with a call-free inner loop!
        let small_inlinable_loop = insts.len() <= 80 && pre_call_ops <= 8 && pre_unsupported_ops == 0;
        let mut has_call_free_loop = small_inlinable_loop;
        for (i, di) in insts.iter().enumerate() {
            if let Some(target) = branch_target(&di.op)
                && target <= di.pc
            {
                let mut loop_calls = 0usize;
                let mut loop_work = 0usize;
                for m in &insts[..=i] {
                    if m.pc >= target {
                        match m.op {
                            DecodedOp::Call { .. }
                            | DecodedOp::Construct { .. }
                            | DecodedOp::Call0 { .. }
                            | DecodedOp::Call1 { .. }
                            | DecodedOp::Call2 { .. }
                            | DecodedOp::Call3 { .. }
                            | DecodedOp::CallThis0 { .. }
                            | DecodedOp::CallThis1 { .. }
                            | DecodedOp::CallThis2 { .. }
                            | DecodedOp::CallProp0 { .. }
                            | DecodedOp::CallProp1 { .. }
                            | DecodedOp::CallProp2 { .. } => loop_calls += 1,
                            DecodedOp::Add { .. }
                            | DecodedOp::AddN { .. }
                            | DecodedOp::Sub { .. }
                            | DecodedOp::SubN { .. }
                            | DecodedOp::Mul { .. }
                            | DecodedOp::MulN { .. }
                            | DecodedOp::GetByVal { .. }
                            | DecodedOp::PutByVal { .. }
                            | DecodedOp::IncAndJLessN { .. } => loop_work += 1,
                            _ => {}
                        }
                    }
                }
                if loop_calls == 0 && loop_work >= 2 {
                    has_call_free_loop = true;
                    break;
                }
            }
        }
        if !has_call_free_loop {
            return false;
        }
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

pub(crate) fn compute_bc_block_liveness(
    bb_insts: &[Vec<DecodedInst>],
    pc_to_bb: &BTreeMap<usize, BlockId>,
    nregs: usize,
    handlers: &[ibex_bc::format::ExceptionHandler],
) -> (Vec<Vec<bool>>, Vec<Vec<bool>>) {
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
        if !handlers.is_empty()
            && let (Some(first), Some(last)) = (bb_insts[bi].first(), bb_insts[bi].last())
        {
            let b_start = first.pc as u32;
            let b_end = (last.pc + last.len) as u32;
            for h in handlers {
                if b_start < h.try_end && b_end > h.try_start
                    && let Some(&hbb) = pc_to_bb.get(&(h.handler_pc as usize))
                {
                    let hi = hbb.0 as usize;
                    if !succs[bi].contains(&hi) {
                        succs[bi].push(hi);
                    }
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
    let mut live_out = vec![vec![false; nregs]; nb];
    for bi in 0..nb {
        for &s in &succs[bi] {
            for r in 0..nregs {
                if live_in[s][r] {
                    live_out[bi][r] = true;
                }
            }
        }
    }
    (live_in, live_out)
}

/// Compute per-instruction bytecode register liveness (`live_before[di_idx][r]`) inside one block
/// by walking backwards from `block_live_out`. Used by `mk_deopt` so `DeoptState` snapshots ONLY
/// registers genuinely read at or after `deopt_pc`, cutting `farcode` and compile time by 4–8×!
pub(crate) fn compute_block_inst_live_before(
    insts: &[DecodedInst],
    block_live_out: &[bool],
    nregs: usize,
) -> Vec<Vec<bool>> {
    let mut out = vec![vec![false; nregs]; insts.len()];
    let mut live = block_live_out.to_vec();
    let mut reads = Vec::new();
    let mut writes = Vec::new();
    for i in (0..insts.len()).rev() {
        reads.clear();
        writes.clear();
        decoded_reg_rw(&insts[i].op, nregs, &mut reads, &mut writes);
        for &w in &writes {
            if (w as usize) < nregs {
                live[w as usize] = false;
            }
        }
        for &r in &reads {
            if (r as usize) < nregs {
                live[r as usize] = true;
            }
        }
        out[i] = live.clone();
    }
    out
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

/// Pre-scan single-def registers initialized in `bb0` (or function entry params) so every loop-body
/// block knows which bytecode registers stably hold a same-module closure `fn_id` or a live
/// `TypedArray` (`kind` in `{0, 5, 6, 8}`) without needing full inter-block dataflow!
#[allow(clippy::type_complexity)]
pub(crate) fn scan_bb0_invariant_hints(
    bb_insts: &[Vec<DecodedInst>],
    nregs: usize,
    view: &ibex_bc::format::ModuleView<'_>,
    snap: &crate::snapshot::FeedbackSnapshot,
) -> (Vec<Option<u32>>, Vec<Option<u8>>, Vec<Option<u32>>) {
    let mut inv_closure: Vec<Option<u32>> = vec![None; nregs];
    let mut inv_ta: Vec<Option<u8>> = vec![None; nregs];
    let mut inv_native: Vec<Option<u32>> = vec![None; nregs];
    let mut reg_uv_src: Vec<Option<u8>> = vec![None; nregs];
    let mut reg_is_this = vec![false; nregs];
    let mut reg_ta_kind: Vec<Option<u8>> = vec![None; nregs];
    let mut reg_ta_ctor_kind: Vec<Option<u8>> = vec![None; nregs];
    let mut reg_direct_closure: Vec<Option<u32>> = vec![None; nregs];
    for (&r, &k) in &snap.param_ta_kinds {
        if (r as usize) < nregs {
            reg_ta_kind[r as usize] = Some(k);
        }
    }
    for (&r, &cfid) in &snap.param_closures {
        if (r as usize) < nregs {
            reg_direct_closure[r as usize] = Some(cfid);
        }
    }
    if let Some(bb0) = bb_insts.first() {
        for di in bb0 {
            match di.op {
                DecodedOp::GetGlobalById { dst, atom, .. } => {
                    if (dst as usize) < nregs {
                        reg_is_this[dst as usize] = false;
                        reg_ta_kind[dst as usize] = None;
                        reg_ta_ctor_kind[dst as usize] = match view.string_to_rust(atom as u32).as_deref() {
                            Some("Uint8Array") => Some(0),
                            Some("Int32Array") => Some(5),
                            Some("Uint32Array") => Some(6),
                            Some("Float64Array") => Some(8),
                            _ => None,
                        };
                    }
                }
                DecodedOp::Construct { dst, base, .. } => {
                    if (dst as usize) < nregs && (base as usize) < nregs {
                        reg_is_this[dst as usize] = false;
                        reg_ta_kind[dst as usize] = reg_ta_ctor_kind[base as usize];
                        reg_ta_ctor_kind[dst as usize] = None;
                    }
                }
                DecodedOp::LoadThis(dst) => {
                    if (dst as usize) < nregs {
                        reg_is_this[dst as usize] = true;
                        reg_ta_ctor_kind[dst as usize] = None;
                    }
                }
                DecodedOp::GetUpval { dst, idx } => {
                    if (dst as usize) < nregs {
                        reg_uv_src[dst as usize] = Some(idx);
                        if let Some(&k) = snap.upval_ta_kinds.get(&idx) {
                            reg_ta_kind[dst as usize] = Some(k);
                        }
                    }
                }
                DecodedOp::GetUpvals { dst, start, count } => {
                    for k in 0..count {
                        let r = (dst + k) as usize;
                        if r < nregs {
                            reg_uv_src[r] = Some(start + k);
                            if let Some(&tk) = snap.upval_ta_kinds.get(&(start + k)) {
                                reg_ta_kind[r] = Some(tk);
                            }
                        }
                    }
                }
                DecodedOp::LoadCell { dst, cell } => {
                    if (dst as usize) < nregs && (cell as usize) < nregs {
                        if let Some(ui) = reg_uv_src[cell as usize] {
                            reg_uv_src[dst as usize] = Some(ui);
                        }
                        if let Some(tk) = reg_ta_kind[cell as usize] {
                            reg_ta_kind[dst as usize] = Some(tk);
                        }
                    }
                }
                DecodedOp::GetById { dst, obj, ic, .. } => {
                    if (dst as usize) < nregs && (obj as usize) < nregs {
                        if reg_is_this[obj as usize]
                            && let Some(&crate::snapshot::IcHint::MonoOwnInline { slot, .. }) =
                                snap.ic_hints.get(&ic)
                            && let Some(&tk) = snap.this_slot_ta_kinds.get(&slot)
                        {
                            reg_ta_kind[dst as usize] = Some(tk);
                        }
                        if let Some(&crate::snapshot::IcHint::ProtoJsMethod { fn_id: cfid, .. }) =
                            snap.ic_hints.get(&ic)
                        {
                            reg_direct_closure[dst as usize] = Some(cfid);
                        }
                    }
                }
                DecodedOp::Mov { dst, src } => {
                    if (dst as usize) < nregs && (src as usize) < nregs {
                        reg_is_this[dst as usize] = reg_is_this[src as usize];
                        if reg_uv_src[src as usize].is_some() {
                            reg_uv_src[dst as usize] = reg_uv_src[src as usize];
                        }
                        if reg_ta_kind[src as usize].is_some() {
                            reg_ta_kind[dst as usize] = reg_ta_kind[src as usize];
                        }
                        if reg_direct_closure[src as usize].is_some() {
                            reg_direct_closure[dst as usize] = reg_direct_closure[src as usize];
                        }
                    }
                }
                _ => {
                    if let Some(d) = decoded_dst_reg(&di.op)
                        && (d as usize) < nregs
                    {
                        reg_is_this[d as usize] = false;
                        reg_ta_kind[d as usize] = None;
                    }
                }
            }
        }
    }
    let mut written_outside_bb0 = vec![false; nregs];
    let mut rtmp = Vec::new();
    let mut wtmp = Vec::new();
    for blk in bb_insts.iter().skip(1) {
        for di in blk {
            rtmp.clear();
            wtmp.clear();
            decoded_reg_rw(&di.op, nregs, &mut rtmp, &mut wtmp);
            for &w in &wtmp {
                if (w as usize) < nregs {
                    written_outside_bb0[w as usize] = true;
                }
            }
        }
    }
    for r in 0..nregs {
        if written_outside_bb0[r] {
            continue;
        }
        if let Some(ui) = reg_uv_src[r] {
            if let Some(&cfid) = snap.upval_closures.get(&ui) {
                inv_closure[r] = Some(cfid);
            }
            if let Some(&nbid) = snap.upval_natives.get(&ui) {
                inv_native[r] = Some(nbid);
            }
        }
        if inv_closure[r].is_none()
            && let Some(cfid) = reg_direct_closure[r]
        {
            inv_closure[r] = Some(cfid);
        }
        if let Some(tk) = reg_ta_kind[r] {
            inv_ta[r] = Some(tk);
        }
    }
    (inv_closure, inv_ta, inv_native)
}

/// Post-lowering HIR profitability gate (`LLP 0029` §3.5):
/// Keep `dispatch.c` for call-heavy dynamic glue where C computed-goto beats JIT->C helper bounce,
/// while ALWAYS compiling genuine numeric/bitwise/string/TypedArray/inlined-method loops!
pub(crate) fn is_hir_worth_compiling(
    hir: &crate::hir::HirFunction,
    code_len: u32,
    nregs: usize,
) -> bool {
    use crate::hir::{BlockId, HirOp, Terminator};
    if matches!(hir.blocks[0].term, Terminator::Deopt { .. })
        && hir.blocks[0].insts.len() <= nregs + 2
    {
        return false;
    }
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
        return false;
    }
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
            Terminator::Jump {
                target,
                is_backedge: true,
                ..
            } => mark_target(target),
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
    let mut loop_pure_compute_ops = 0usize;
    let mut loop_call_ops = 0usize;
    let mut loop_helper_ops = 0usize;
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
                | HirOp::F64Min { .. }
                | HirOp::F64Max { .. }
                | HirOp::F64Cmp { .. }
                | HirOp::I32Bin { .. }
                | HirOp::I32BitNot(_)
                | HirOp::I32Cmp { .. }
                | HirOp::InlineStrCharCode { .. }
                | HirOp::LoadTypedArrayElem { .. }
                | HirOp::StoreTypedArrayElem { .. }
                | HirOp::DataViewGetU8 { .. }
                | HirOp::DataViewGetU16Be { .. }
                | HirOp::DataViewGetF64Be { .. }
                | HirOp::DataViewSetU8 { .. }
                | HirOp::DataViewSetU16Be { .. }
                | HirOp::StoreTaElemSilentOob { .. }
                | HirOp::ArrayPushRet { .. } => {
                    native_ops += 1;
                    pure_compute_ops += 1;
                    if in_loop {
                        loop_native_ops += 1;
                        loop_pure_compute_ops += 1;
                    }
                }
                HirOp::LoadObjSlot { .. }
                | HirOp::LoadObjSlotPoly2 { .. }
                | HirOp::LoadObjOverflowSlot { .. }
                | HirOp::StoreObjSlot { .. }
                | HirOp::StoreObjOverflowSlot { .. }
                | HirOp::AllocObjBuf { .. }
                | HirOp::AllocArrBuf { .. }
                | HirOp::GetByVal { .. }
                | HirOp::PutByVal { .. } => {
                    native_ops += 1;
                    if in_loop {
                        loop_native_ops += 1;
                    }
                }
                HirOp::Call { .. }
                | HirOp::CallProp { .. }
                | HirOp::Construct { .. }
                | HirOp::CallBuiltinOp { .. } => {
                    helper_ops += 1;
                    call_ops += 1;
                    if in_loop {
                        loop_call_ops += 1;
                        loop_helper_ops += 1;
                    }
                }
                HirOp::GetById { .. }
                | HirOp::PutById { .. }
                | HirOp::GetGlobalById { .. }
                | HirOp::AllocObj { .. }
                | HirOp::AllocArr { .. }
                | HirOp::AllocClosure { .. }
                | HirOp::AllocClosure1 { .. }
                | HirOp::SetClosureUpval { .. }
                | HirOp::ArrayPush { .. }
                | HirOp::IterOpen { .. }
                | HirOp::IterNext { .. }
                | HirOp::IterClose { .. }
                | HirOp::StoreCell { .. } => {
                    helper_ops += 1;
                    if in_loop {
                        loop_helper_ops += 1;
                    }
                }
                _ => {}
            }
        }
    }
    let has_pure_hot_loop = has_native_loop
        && loop_call_ops == 0
        && loop_native_ops >= 3
        && (loop_pure_compute_ops >= 3 || (loop_pure_compute_ops >= 1 && loop_helper_ops * 2 <= loop_native_ops));
    if !has_pure_hot_loop {
        if (helper_ops > 0 && helper_ops * 2 > native_ops) || (code_len > 2048 && helper_ops >= 8) {
            return false;
        }
        if call_ops > 0 && pure_compute_ops < call_ops * 3 {
            return false;
        }
        if !has_native_loop {
            // Only compile straight-line functions with genuine numeric/bitwise/TypedArray compute
            // (`orient2d`, `_hashKey`, `_addTriangle`, `_link`, `intersects`, `calcBM25Score`, `vNum`, `vStr`).
            // Leave pure object-literal factories (`ReactElement`, `buildResolveInfo`, Prettier AST builders)
            // in `dispatch.c` to eliminate cold compile tax with zero execution regression!
            let ok_straight = code_len <= 256
                && ((call_ops == 0 && (pure_compute_ops >= 2 || (pure_compute_ops >= 1 && native_ops >= 3)))
                    || (call_ops <= 3 && native_ops >= call_ops * 2 && pure_compute_ops >= 4));
            if !ok_straight {
                return false;
            }
        }
    }
    // Reject large call-heavy switch/dispatchers (e.g. Prettier `fn#2029` 194 blocks / 10 calls /
    // 8 math ops, `fn#2203` 16 calls / 5 math ops) where compile time + I-cache pressure exceeds
    // runtime win, while keeping genuine compute/TA/string loops (`MiniSearch recurse`, `Delaunay`)!
    if call_ops > 0 && pure_compute_ops < call_ops * 2 && loop_pure_compute_ops < 8 {
        return false;
    }
    if hir.blocks.len() > 64 && pure_compute_ops < 20 {
        return false;
    }
    if code_len > 1536 && pure_compute_ops < 12 {
        return false;
    }
    true
}
