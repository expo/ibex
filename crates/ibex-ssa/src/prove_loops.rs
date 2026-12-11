//! Split counted-i32 loop narrowing & GC-free TypedArray loop promotion passes
//! (`prove_loops.rs`), keeping `prove.rs` well under the 1,500-line cap (`rules/RULES.md`).

use crate::hir::{CmpOp, Effect, HirFunction, HirOp, InstId, Terminator, ValId};
use crate::prove::{compute_dom_tree, dominates};
use crate::rules::apply_replacements;
use std::collections::{HashMap, HashSet};

pub(crate) fn narrow_counted_i32_loops(hir: &mut HirFunction) {
    hir.recompute_preds();
    let (idom, _) = compute_dom_tree(hir);
    let n = hir.blocks.len();
    for hdr in 1..n {
        let back_preds: Vec<usize> = hir.blocks[hdr]
            .preds
            .iter()
            .map(|p| p.0 as usize)
            .filter(|&p| dominates(&idom, hdr, p))
            .collect();
        if back_preds.len() != 1 {
            continue;
        }
        let non_back: Vec<usize> = hir.blocks[hdr]
            .preds
            .iter()
            .map(|p| p.0 as usize)
            .filter(|&p| !dominates(&idom, hdr, p))
            .collect();
        if non_back.len() != 1 {
            continue;
        }
        let preheader = non_back[0];
        let back_bb = back_preds[0];
        let hdr_id = crate::hir::BlockId(hdr as u32);
        let pre_args = match edge_args_to(&hir.blocks[preheader].term, hdr_id) {
            Some(a) => a,
            None => continue,
        };
        let back_args = match edge_args_to(&hir.blocks[back_bb].term, hdr_id) {
            Some(a) => a,
            None => continue,
        };

        let num_params = hir.blocks[hdr].params.len();
        for pi in 0..num_params {
            if hir.blocks[hdr].param_types[pi].repr != crate::hir::Repr::F64 {
                continue;
            }
            let pval = hir.blocks[hdr].params[pi];
            let init_v = pre_args[pi];
            let next_v = back_args[pi];
            // 1. Check `init_v` is `ConstF64(k)` with exact non-negative integer `0 <= k <= 0x3FFF_FFFF`.
            let init_k = match hir.inst(init_v).op {
                HirOp::ConstF64(bits) if bits != (1u64 << 63) => {
                    let d = f64::from_bits(bits);
                    let k = d as i32;
                    if d.is_finite() && (k as f64) == d && (0..=0x3FFF_FFFF).contains(&k) {
                        k
                    } else {
                        continue;
                    }
                }
                _ => continue,
            };
            // 2. Check `next_v` is `pval + step` OR a chain of `1..=8` `F64Bin(Add, prev, ConstF64(s))`
            //    (handles `ibex-compile`'s 4x-unrolled loops like `m-loop`: `v43=i+1, v50=v43+1, v57=v50+1, v65=v57+1`!).
            let mut chain: Vec<(ValId, ValId, i32)> = Vec::new(); // (val, prev, delta) from tail -> head
            let mut cur = next_v;
            let mut total_step: i32 = 0;
            let mut matched_chain = false;
            for _ in 0..8 {
                let HirOp::F64Bin {
                    op: crate::hir::NumBinOp::Add,
                    a,
                    b,
                } = hir.inst(cur).op
                else {
                    break;
                };
                let step_pair = match (&hir.inst(a).op, &hir.inst(b).op) {
                    (_, &HirOp::ConstF64(bits)) => {
                        let d = f64::from_bits(bits);
                        let s = d as i32;
                        (d.is_finite() && (s as f64) == d && (1..=64).contains(&s)).then_some((a, s))
                    }
                    (&HirOp::ConstF64(bits), _) => {
                        let d = f64::from_bits(bits);
                        let s = d as i32;
                        (d.is_finite() && (s as f64) == d && (1..=64).contains(&s)).then_some((b, s))
                    }
                    _ => None,
                };
                let Some((prev, s)) = step_pair else {
                    break;
                };
                total_step += s;
                if total_step > 64 {
                    break;
                }
                chain.push((cur, prev, s));
                if prev == pval {
                    matched_chain = true;
                    break;
                }
                cur = prev;
            }
            if !matched_chain {
                continue;
            }
            chain.reverse(); // now in topological order: [pval+s0, prev+s1, ..., next_v]
            let step_k = total_step;
            // 3. Verify `hdr` or `back_bb` guards `pval < limit` (or `next_v < limit`) with an upper bound
            //    guaranteed `< i32::MAX - step_k` so `i + step_k` can NEVER overflow `i32`!
            let find_safe_limit = |cmp_val: ValId, target_var: ValId| -> Option<(ValId, SafeLimitKind)> {
                if let HirOp::F64Cmp { op: CmpOp::Lt, a, b } = hir.inst(cmp_val).op
                    && a == target_var
                {
                    match hir.inst(b).op {
                        HirOp::ConstF64(bits) if bits != (1u64 << 63) => {
                            let d = f64::from_bits(bits);
                            let lim = d as i32;
                            if d.is_finite()
                                && (lim as f64) == d
                                && lim >= 0
                                && lim <= i32::MAX - step_k
                            {
                                return Some((b, SafeLimitKind::ConstI32(lim)));
                            }
                        }
                        HirOp::GuardNum { val: gv, .. } => {
                            if let HirOp::GetLength { obj, .. } = hir.inst(gv).op {
                                return Some((b, SafeLimitKind::GetLengthObj(obj)));
                            }
                        }
                        HirOp::I32ToF64(iv) => {
                            if matches!(hir.inst(iv).op, HirOp::ArrOrTaLen(_) | HirOp::InlineStrLen(_)) {
                                return Some((b, SafeLimitKind::ExistingI32(iv)));
                            }
                        }
                        _ => {}
                    }
                }
                None
            };
            let cmp_cand: Option<(ValId, ValId, SafeLimitKind)> = match hir.blocks[hdr].term {
                Terminator::Branch { cond, .. } => {
                    find_safe_limit(cond, pval).map(|(lim, k)| (cond, lim, k))
                }
                _ => None,
            }
            .or_else(|| match hir.blocks[back_bb].term {
                Terminator::Branch { cond, .. } => {
                    find_safe_limit(cond, next_v).map(|(lim, k)| (cond, lim, k))
                }
                _ => None,
            });
            let Some((cmp_val, _lim_val, lim_kind)) = cmp_cand else {
                continue;
            };
            // Check if `lim_kind` is `GetLengthObj(obj)` — ensure `obj` has a `GuardTypedArray` or
            // `GuardInlineAsciiStr` dominating `hdr` (so its length fits in `0..=0x7FFF_FF00`, since
            // Ibex3 cage size is <= 2 GiB and `Uint8Array` / `String` max length is `< 2^30`!).
            let lim_i32_val: ValId = match lim_kind {
                SafeLimitKind::ConstI32(k) => {
                    let ppc = hir.blocks[preheader].bc_pc;
                    hir.emit(
                        crate::hir::BlockId(preheader as u32),
                        ppc,
                        crate::hir::ValueType::i32_range(k, k),
                        HirOp::ConstI32(k),
                    )
                }
                SafeLimitKind::ExistingI32(iv) => iv,
                SafeLimitKind::GetLengthObj(obj) => {
                    // Find a dominating `GuardTypedArray { val: obj, .. }` or `GuardInlineAsciiStr { val: obj, .. }` in `preheader`!
                    let guarded = hir.blocks[preheader].insts.iter().find_map(|&id| {
                        let ins = &hir.insts[id.0 as usize];
                        if !ins.dead {
                            match ins.op {
                                HirOp::GuardTypedArray { val, .. }
                                | HirOp::GuardPackedDoubleArr { val, .. }
                                | HirOp::GuardPackedValuesArr { val, .. }
                                    if val == obj =>
                                {
                                    Some((ins.val, false))
                                }
                                HirOp::GuardInlineAsciiStr { val, .. } if val == obj => Some((ins.val, true)),
                                _ => None,
                            }
                        } else {
                            None
                        }
                    });
                    let Some((gval, is_str)) = guarded else {
                        continue;
                    };
                    let ppc = hir.blocks[preheader].bc_pc;
                    if is_str {
                        hir.emit(
                            crate::hir::BlockId(preheader as u32),
                            ppc,
                            crate::hir::ValueType::i32_range(0, i32::MAX - step_k),
                            HirOp::InlineStrLen(gval),
                        )
                    } else {
                        hir.emit(
                            crate::hir::BlockId(preheader as u32),
                            ppc,
                            crate::hir::ValueType::i32_range(0, i32::MAX - step_k),
                            HirOp::ArrOrTaLen(gval),
                        )
                    }
                }
            };
            // Ensure all uses of `pval` and `next_v` are compatible with `i32` narrowing (or can read
            // `I32ToF64(pval)` if needed): specifically, avoid narrowing if `pval` is ONLY used as `f64`
            // arithmetic with no `F64ToI32` use AND `step_k` doesn't benefit (Wait: narrowing `i` STILL
            // makes `i++` and `i < len` integer ops even when `s += i`!). Check that `next_v` has no
            // external uses outside `back_bb` terminator / `cmp_val` / `DeoptState` / `F64ToI32`.
            // Check that every value in `chain` (`pval+s0 .. next_v`) only feeds other chain links,
            // `cmp_val`, `F64ToI32`, or `DeoptState` (so rewriting the entire chain to `I32Bin(Add)` is 100% type-safe!).
            let chain_vals: Vec<ValId> = chain.iter().map(|&(v, _, _)| v).collect();
            let mut safe_next_uses = true;
            for inst in &hir.insts {
                if inst.dead || inst.val == cmp_val || chain_vals.contains(&inst.val) {
                    continue;
                }
                let mut uses_chain = false;
                inst.op.for_each_use(|u| {
                    if chain_vals.contains(&u) {
                        uses_chain = true;
                    }
                });
                if uses_chain && !matches!(inst.op, HirOp::F64ToI32(_)) {
                    safe_next_uses = false;
                    break;
                }
            }
            // Check if `next_v` escapes as an `F64` edge arg to the loop-exit block (`back_bb`'s non-header
            // branch target, e.g. `ibex-compile` 4x-unrolled loop passing `next_v` to the scalar tail!).
            let mut next_escapes_on_back_exit = false;
            for (bi2, b2) in hir.blocks.iter().enumerate() {
                match &b2.term {
                    Terminator::Return(v) if chain_vals.contains(v) => {
                        safe_next_uses = false;
                    }
                    Terminator::Jump { target, args, .. } => {
                        for (ai, &a) in args.iter().enumerate() {
                            if chain_vals.contains(&a) && !(*target == hdr_id && ai == pi) {
                                safe_next_uses = false;
                            }
                        }
                    }
                    Terminator::Branch {
                        then_bb,
                        then_args,
                        else_bb,
                        else_args,
                        ..
                    } => {
                        for (ai, &a) in then_args.iter().enumerate() {
                            if chain_vals.contains(&a) && !(*then_bb == hdr_id && ai == pi) {
                                if bi2 == back_bb && a == next_v {
                                    next_escapes_on_back_exit = true;
                                } else {
                                    safe_next_uses = false;
                                }
                            }
                        }
                        for (ai, &a) in else_args.iter().enumerate() {
                            if chain_vals.contains(&a) && !(*else_bb == hdr_id && ai == pi) {
                                if bi2 == back_bb && a == next_v {
                                    next_escapes_on_back_exit = true;
                                } else {
                                    safe_next_uses = false;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            if !safe_next_uses {
                continue;
            }
            // Rewrite!
            // a) Emit `ConstI32(init_k)` in `preheader`.
            let ppc = hir.blocks[preheader].bc_pc;
            let init_i32 = hir.emit(
                crate::hir::BlockId(preheader as u32),
                ppc,
                crate::hir::ValueType::i32_range(init_k, init_k),
                HirOp::ConstI32(init_k),
            );
            // b) Promote `hdr.params[pi]` from `F64` -> `I32` (`i32_min = init_k >= 0`)!
            hir.blocks[hdr].param_types[pi] = crate::hir::ValueType::i32_range(init_k, i32::MAX);
            let p_iid = hir.val_to_inst[pval.0 as usize];
            hir.insts[p_iid.0 as usize].ty = crate::hir::ValueType::i32_range(init_k, i32::MAX);
            // c) Rewrite every step in `chain` from `F64Bin(Add, prev, delta)` -> `I32Bin(Add, prev, ConstI32(delta))`!
            for &(cv, prev, delta) in &chain {
                let d_i32 = hir.emit(
                    crate::hir::BlockId(preheader as u32),
                    ppc,
                    crate::hir::ValueType::i32_range(delta, delta),
                    HirOp::ConstI32(delta),
                );
                let c_iid = hir.val_to_inst[cv.0 as usize];
                hir.insts[c_iid.0 as usize].op = HirOp::I32Bin {
                    op: crate::hir::IntBinOp::Add,
                    a: prev,
                    b: d_i32,
                };
                hir.insts[c_iid.0 as usize].ty = crate::hir::ValueType::i32_range(init_k, i32::MAX);
            }
            let next_iid = hir.val_to_inst[next_v.0 as usize];
            // d) Rewrite `cmp_val` from `F64Cmp(Lt, var, lim)` -> `I32Cmp(Lt, var, lim_i32_val)`!
            let cmp_iid = hir.val_to_inst[cmp_val.0 as usize];
            let cmp_lhs = match hir.insts[cmp_iid.0 as usize].op {
                HirOp::F64Cmp { a, .. } => a,
                _ => pval,
            };
            hir.insts[cmp_iid.0 as usize].op = HirOp::I32Cmp {
                op: CmpOp::Lt,
                a: cmp_lhs,
                b: lim_i32_val,
            };
            // e) Rewrite edge arg `preheader -> hdr[pi]` to `init_i32`!
            rewrite_edge_arg(&mut hir.blocks[preheader].term, hdr_id, pi, init_i32);
            // f) Rewrite any `F64ToI32(pval | chain_val)` -> the unboxed `i32` directly!
            let mut need_f64_p = false;
            let mut rep: Vec<Option<ValId>> = vec![None; hir.val_to_inst.len()];
            for idx in 0..hir.insts.len() {
                if hir.insts[idx].dead
                    || idx == cmp_iid.0 as usize
                    || chain_vals.contains(&hir.insts[idx].val)
                {
                    continue;
                }
                match hir.insts[idx].op {
                    HirOp::F64ToI32(u) if u == pval || chain_vals.contains(&u) => {
                        rep[hir.insts[idx].val.0 as usize] = Some(u);
                        hir.insts[idx].dead = true;
                    }
                    _ => {
                        hir.insts[idx].op.for_each_use(|u| {
                            if u == pval {
                                need_f64_p = true;
                            }
                        });
                    }
                }
            }
            for (bi2, b2) in hir.blocks.iter().enumerate() {
                match &b2.term {
                    Terminator::Return(v) if *v == pval => {}
                    Terminator::Jump { target, args, .. } => {
                        for (ai, &a) in args.iter().enumerate() {
                            if a == pval && !(*target == hdr_id && ai == pi) {
                                need_f64_p = true;
                            }
                        }
                    }
                    Terminator::Branch {
                        then_bb,
                        then_args,
                        else_bb,
                        else_args,
                        ..
                    } => {
                        for (ai, &a) in then_args.iter().enumerate() {
                            if a == pval && !(*then_bb == hdr_id && ai == pi) {
                                need_f64_p = true;
                            }
                        }
                        for (ai, &a) in else_args.iter().enumerate() {
                            if a == pval && !(*else_bb == hdr_id && ai == pi) {
                                need_f64_p = true;
                            }
                        }
                    }
                    _ => {
                        let _ = bi2;
                    }
                }
            }
            if rep.iter().any(Option::is_some) {
                apply_replacements(hir, &rep);
            }
            if next_escapes_on_back_exit {
                let bpc = hir.blocks[back_bb].bc_pc;
                let nf = hir.emit(
                    crate::hir::BlockId(back_bb as u32),
                    bpc,
                    crate::hir::ValueType::UNBOXED_F64,
                    HirOp::I32ToF64(next_v),
                );
                if let Terminator::Branch {
                    then_bb,
                    then_args,
                    else_bb,
                    else_args,
                    ..
                } = &mut hir.blocks[back_bb].term
                {
                    if *then_bb != hdr_id {
                        for a in then_args.iter_mut() {
                            if *a == next_v {
                                *a = nf;
                            }
                        }
                    }
                    if *else_bb != hdr_id {
                        for a in else_args.iter_mut() {
                            if *a == next_v {
                                *a = nf;
                            }
                        }
                    }
                }
            }
            if need_f64_p {
                let f_id = InstId(hir.insts.len() as u32);
                let f_val = ValId(hir.val_to_inst.len() as u32);
                hir.val_to_inst.push(f_id);
                hir.insts.push(crate::hir::HirInst {
                    id: f_id,
                    val: f_val,
                    ty: crate::hir::ValueType::UNBOXED_F64,
                    op: HirOp::I32ToF64(pval),
                    bc_pc: hir.blocks[hdr].bc_pc,
                    dead: false,
                });
                for idx in 0..hir.insts.len() {
                    if idx == f_id.0 as usize
                        || idx == next_iid.0 as usize
                        || idx == cmp_iid.0 as usize
                        || hir.insts[idx].dead
                    {
                        continue;
                    }
                    // Keep `i32` consumers (`LoadTypedArrayElem`, `StoreTypedArrayElem`, `GuardBounds`, `InlineStrCharCode`, `I32Bin`, `I32Cmp`) on `pval` directly!
                    if matches!(
                        hir.insts[idx].op,
                        HirOp::LoadTypedArrayElem { .. }
                            | HirOp::LoadPackedDoubleElem { .. }
                            | HirOp::LoadPackedValuesElem { .. }
                            | HirOp::StoreTypedArrayElem { .. }
                            | HirOp::StoreTaElemSilentOob { .. }
                            | HirOp::LoadTaElemFast { .. }
                            | HirOp::StoreTaElemFast { .. }
                            | HirOp::GuardBounds { .. }
                            | HirOp::InlineStrCharCode { .. }
                            | HirOp::I32Bin { .. }
                            | HirOp::I32Cmp { .. }
                    ) {
                        continue;
                    }
                    hir.insts[idx].op.rewrite_uses(|u| {
                        if *u == pval {
                            *u = f_val;
                        }
                    });
                }
                for b2 in &mut hir.blocks {
                    match &mut b2.term {
                        Terminator::Jump { target, args, .. } => {
                            for (ai, a) in args.iter_mut().enumerate() {
                                if *a == pval && !(*target == hdr_id && ai == pi) {
                                    *a = f_val;
                                }
                            }
                        }
                        Terminator::Branch {
                            then_bb,
                            then_args,
                            else_bb,
                            else_args,
                            ..
                        } => {
                            for (ai, a) in then_args.iter_mut().enumerate() {
                                if *a == pval && !(*then_bb == hdr_id && ai == pi) {
                                    *a = f_val;
                                }
                            }
                            for (ai, a) in else_args.iter_mut().enumerate() {
                                if *a == pval && !(*else_bb == hdr_id && ai == pi) {
                                    *a = f_val;
                                }
                            }
                        }
                        _ => {}
                    }
                }
                hir.blocks[hdr].insts.insert(0, f_id);
            }
        }
    }
}

enum SafeLimitKind {
    ConstI32(i32),
    ExistingI32(ValId),
    GetLengthObj(ValId),
}

fn edge_args_to(term: &Terminator, target_bb: crate::hir::BlockId) -> Option<Vec<ValId>> {
    match term {
        Terminator::Jump { target, args, .. } if *target == target_bb => Some(args.clone()),
        Terminator::Branch {
            then_bb,
            then_args,
            else_bb,
            else_args,
            ..
        } => {
            if *then_bb == target_bb && *else_bb != target_bb {
                Some(then_args.clone())
            } else if *else_bb == target_bb && *then_bb != target_bb {
                Some(else_args.clone())
            } else {
                None
            }
        }
        _ => None,
    }
}

fn rewrite_edge_arg(
    term: &mut Terminator,
    target_bb: crate::hir::BlockId,
    pi: usize,
    new_val: ValId,
) {
    match term {
        Terminator::Jump { target, args, .. } if *target == target_bb => {
            args[pi] = new_val;
        }
        Terminator::Branch {
            then_bb,
            then_args,
            else_bb,
            else_args,
            ..
        } => {
            if *then_bb == target_bb {
                then_args[pi] = new_val;
            }
            if *else_bb == target_bb {
                else_args[pi] = new_val;
            }
        }
        _ => {}
    }
}

/// Promote `LoadTypedArrayElem` / `StoreTypedArrayElem` inside GC-free natural loops into hoisted
/// `LoadTaDataPtr` + `ArrOrTaLen` + `GuardBounds` (eliminated by `walk_dom`!) + 2-instruction
/// `LoadTaElemFast` / `StoreTaElemFast`!
///
/// Safety invariant (verified by `check_lir`!):
/// - `LoadTaDataPtr` produces `Repr::RawPtr`, so we ONLY perform this promotion when the ENTIRE
///   natural loop contains ZERO `Effect::MAY_GC` instructions (and no calls/allocs)!
/// - `FuelCheck` (`ibex_slow_budget`) NEVER triggers GC or detaches ArrayBuffers!
pub(crate) fn promote_gc_free_ta_loops(hir: &mut HirFunction) {
    hir.recompute_preds();
    let (idom, _) = compute_dom_tree(hir);
    let n = hir.blocks.len();
    for hdr in 1..n {
        let back_preds: Vec<usize> = hir.blocks[hdr]
            .preds
            .iter()
            .map(|p| p.0 as usize)
            .filter(|&p| dominates(&idom, hdr, p))
            .collect();
        if back_preds.is_empty() {
            continue;
        }
        let non_back: Vec<usize> = hir.blocks[hdr]
            .preds
            .iter()
            .map(|p| p.0 as usize)
            .filter(|&p| !dominates(&idom, hdr, p))
            .collect();
        if non_back.len() != 1 {
            continue;
        }
        let preheader = non_back[0];
        let mut loop_blocks = HashSet::new();
        loop_blocks.insert(hdr);
        let mut stack = back_preds;
        while let Some(b) = stack.pop() {
            if loop_blocks.insert(b) {
                for &p in &hir.blocks[b].preds {
                    stack.push(p.0 as usize);
                }
            }
        }
        // Check: ZERO `Effect::MAY_GC` instructions anywhere inside the loop!
        let mut has_gc = false;
        let mut loop_defs = HashSet::new();
        for &lb in &loop_blocks {
            for &p in &hir.blocks[lb].params {
                loop_defs.insert(p);
            }
            for &id in &hir.blocks[lb].insts {
                let inst = &hir.insts[id.0 as usize];
                if !inst.dead {
                    loop_defs.insert(inst.val);
                    if inst.op.effect().has(Effect::MAY_GC) {
                        has_gc = true;
                        break;
                    }
                }
            }
            if has_gc {
                break;
            }
        }
        if has_gc {
            continue;
        }
        // Check if `preheader` has a valid `DeoptState` for hoisting `LoadTaDataPtr` (reuse the
        // `GuardTypedArray` deopt ID in `preheader`, since `GuardTypedArray` already lives there!).
        let mut ta_hoisted: HashMap<ValId, (ValId, ValId)> = HashMap::new(); // ta -> (data_ptr, len)
        for &lb in &loop_blocks {
            let inst_ids = hir.blocks[lb].insts.clone();
            let mut new_insts = Vec::with_capacity(inst_ids.len() + 2);
            for id in inst_ids {
                let inst = hir.insts[id.0 as usize].clone();
                if inst.dead {
                    continue;
                }
                match inst.op {
                    HirOp::LoadTypedArrayElem { ta, idx, kind, deopt }
                        if !loop_defs.contains(&ta) =>
                    {
                        let (dp, len) = *ta_hoisted.entry(ta).or_insert_with(|| {
                            let ppc = hir.blocks[preheader].bc_pc;
                            let g_deopt = crate::rules::inst_deopt_id(&hir.inst(ta).op).unwrap_or(0);
                            let dp_v = hir.emit(
                                crate::hir::BlockId(preheader as u32),
                                ppc,
                                crate::hir::ValueType {
                                    repr: crate::hir::Repr::RawPtr,
                                    tags: 0,
                                    shape_id: 0,
                                    i32_min: 0,
                                    i32_max: 0,
                                },
                                HirOp::LoadTaDataPtr { ta, deopt: g_deopt },
                            );
                            let len_v = hir.emit(
                                crate::hir::BlockId(preheader as u32),
                                ppc,
                                crate::hir::ValueType::i32_range(0, i32::MAX),
                                HirOp::ArrOrTaLen(ta),
                            );
                            (dp_v, len_v)
                        });
                        // Emit `GuardBounds { idx, len, deopt }` right before the load (subsequent `walk_dom` eliminates it if `0 <= idx < len` is proved!)
                        let gb_id = InstId(hir.insts.len() as u32);
                        let gb_val = ValId(hir.val_to_inst.len() as u32);
                        hir.val_to_inst.push(gb_id);
                        hir.insts.push(crate::hir::HirInst {
                            id: gb_id,
                            val: gb_val,
                            ty: crate::hir::ValueType::VOID,
                            op: HirOp::GuardBounds { idx, len, deopt },
                            bc_pc: inst.bc_pc,
                            dead: false,
                        });
                        new_insts.push(gb_id);
                        hir.insts[id.0 as usize].op = HirOp::LoadTaElemFast {
                            data_ptr: dp,
                            idx,
                            kind,
                        };
                        new_insts.push(id);
                    }
                    HirOp::StoreTypedArrayElem { ta, idx, val, kind, deopt }
                        if !loop_defs.contains(&ta) =>
                    {
                        let (dp, len) = *ta_hoisted.entry(ta).or_insert_with(|| {
                            let ppc = hir.blocks[preheader].bc_pc;
                            let g_deopt = crate::rules::inst_deopt_id(&hir.inst(ta).op).unwrap_or(0);
                            let dp_v = hir.emit(
                                crate::hir::BlockId(preheader as u32),
                                ppc,
                                crate::hir::ValueType {
                                    repr: crate::hir::Repr::RawPtr,
                                    tags: 0,
                                    shape_id: 0,
                                    i32_min: 0,
                                    i32_max: 0,
                                },
                                HirOp::LoadTaDataPtr { ta, deopt: g_deopt },
                            );
                            let len_v = hir.emit(
                                crate::hir::BlockId(preheader as u32),
                                ppc,
                                crate::hir::ValueType::i32_range(0, i32::MAX),
                                HirOp::ArrOrTaLen(ta),
                            );
                            (dp_v, len_v)
                        });
                        let gb_id = InstId(hir.insts.len() as u32);
                        let gb_val = ValId(hir.val_to_inst.len() as u32);
                        hir.val_to_inst.push(gb_id);
                        hir.insts.push(crate::hir::HirInst {
                            id: gb_id,
                            val: gb_val,
                            ty: crate::hir::ValueType::VOID,
                            op: HirOp::GuardBounds { idx, len, deopt },
                            bc_pc: inst.bc_pc,
                            dead: false,
                        });
                        new_insts.push(gb_id);
                        hir.insts[id.0 as usize].op = HirOp::StoreTaElemFast {
                            data_ptr: dp,
                            idx,
                            val,
                            kind,
                            deopt,
                        };
                        new_insts.push(id);
                    }
                    _ => new_insts.push(id),
                }
            }
            hir.blocks[lb].insts = new_insts;
        }
    }
    // Also promote intra-block GC-free runs of `>= 3` `LoadTypedArrayElem` / `StoreTypedArrayElem`
    // on the same guarded `ta` (e.g. Delaunator `_legalize` `bb5` reading `coords` 8x + `triangles` 4x,
    // `_addTriangle` `bb0` storing `triangles` 3x, `quicksort`!). Since `LoadTaDataPtr` + `ArrOrTaLen`
    // are emitted at the start of the GC-free run and NEVER live past any `MAY_GC` instruction,
    // `check_lir`'s `RawPtr` GC-safety invariant holds 100%!
    for bi in 0..hir.blocks.len() {
        let inst_ids = hir.blocks[bi].insts.clone();
        // Split block into GC-free segments `[seg_start .. seg_end]` separated by `Effect::MAY_GC`.
        let mut segments: Vec<(usize, usize)> = Vec::new();
        let mut s = 0usize;
        for (idx, &id) in inst_ids.iter().enumerate() {
            let inst = &hir.insts[id.0 as usize];
            if !inst.dead && inst.op.effect().has(Effect::MAY_GC) {
                if idx > s {
                    segments.push((s, idx));
                }
                s = idx + 1;
            }
        }
        if inst_ids.len() > s {
            segments.push((s, inst_ids.len()));
        }
        // Check if any segment has `>= 3` TA accesses on the same `ta`!
        let mut any_promote = false;
        let mut seg_hot_tas: Vec<HashSet<ValId>> = Vec::with_capacity(segments.len());
        for &(a, b) in &segments {
            let mut counts: HashMap<ValId, usize> = HashMap::new();
            for &id in &inst_ids[a..b] {
                let inst = &hir.insts[id.0 as usize];
                if inst.dead {
                    continue;
                }
                match inst.op {
                    HirOp::LoadTypedArrayElem { ta, .. } | HirOp::StoreTypedArrayElem { ta, .. } => {
                        *counts.entry(ta).or_insert(0) += 1;
                    }
                    _ => {}
                }
            }
            let hot: HashSet<ValId> = counts
                .into_iter()
                .filter_map(|(ta, c)| (c >= 3).then_some(ta))
                .collect();
            if !hot.is_empty() {
                any_promote = true;
            }
            seg_hot_tas.push(hot);
        }
        if !any_promote {
            continue;
        }
        let mut new_insts = Vec::with_capacity(inst_ids.len() + 16);
        let mut pos = 0usize;
        for (si, &(a, b)) in segments.iter().enumerate() {
            while pos < a {
                new_insts.push(inst_ids[pos]);
                pos += 1;
            }
            let hot = &seg_hot_tas[si];
            if hot.is_empty() {
                new_insts.extend_from_slice(&inst_ids[a..b]);
                pos = b;
                continue;
            }
            let mut hoisted: HashMap<ValId, (ValId, ValId)> = HashMap::new();
            for &id in &inst_ids[a..b] {
                let inst = hir.insts[id.0 as usize].clone();
                if inst.dead {
                    continue;
                }
                match inst.op {
                    HirOp::LoadTypedArrayElem { ta, idx, kind, deopt } if hot.contains(&ta) => {
                        let (dp, len) = *hoisted.entry(ta).or_insert_with(|| {
                            let dp_id = InstId(hir.insts.len() as u32);
                            let dp_v = ValId(hir.val_to_inst.len() as u32);
                            hir.val_to_inst.push(dp_id);
                            hir.insts.push(crate::hir::HirInst {
                                id: dp_id,
                                val: dp_v,
                                ty: crate::hir::ValueType {
                                    repr: crate::hir::Repr::RawPtr,
                                    tags: 0,
                                    shape_id: 0,
                                    i32_min: 0,
                                    i32_max: 0,
                                },
                                op: HirOp::LoadTaDataPtr { ta, deopt },
                                bc_pc: inst.bc_pc,
                                dead: false,
                            });
                            new_insts.push(dp_id);
                            let len_id = InstId(hir.insts.len() as u32);
                            let len_v = ValId(hir.val_to_inst.len() as u32);
                            hir.val_to_inst.push(len_id);
                            hir.insts.push(crate::hir::HirInst {
                                id: len_id,
                                val: len_v,
                                ty: crate::hir::ValueType::i32_range(0, i32::MAX),
                                op: HirOp::ArrOrTaLen(ta),
                                bc_pc: inst.bc_pc,
                                dead: false,
                            });
                            new_insts.push(len_id);
                            (dp_v, len_v)
                        });
                        let gb_id = InstId(hir.insts.len() as u32);
                        let gb_val = ValId(hir.val_to_inst.len() as u32);
                        hir.val_to_inst.push(gb_id);
                        hir.insts.push(crate::hir::HirInst {
                            id: gb_id,
                            val: gb_val,
                            ty: crate::hir::ValueType::VOID,
                            op: HirOp::GuardBounds { idx, len, deopt },
                            bc_pc: inst.bc_pc,
                            dead: false,
                        });
                        new_insts.push(gb_id);
                        hir.insts[id.0 as usize].op = HirOp::LoadTaElemFast {
                            data_ptr: dp,
                            idx,
                            kind,
                        };
                        new_insts.push(id);
                    }
                    HirOp::StoreTypedArrayElem { ta, idx, val, kind, deopt } if hot.contains(&ta) => {
                        let (dp, len) = *hoisted.entry(ta).or_insert_with(|| {
                            let dp_id = InstId(hir.insts.len() as u32);
                            let dp_v = ValId(hir.val_to_inst.len() as u32);
                            hir.val_to_inst.push(dp_id);
                            hir.insts.push(crate::hir::HirInst {
                                id: dp_id,
                                val: dp_v,
                                ty: crate::hir::ValueType {
                                    repr: crate::hir::Repr::RawPtr,
                                    tags: 0,
                                    shape_id: 0,
                                    i32_min: 0,
                                    i32_max: 0,
                                },
                                op: HirOp::LoadTaDataPtr { ta, deopt },
                                bc_pc: inst.bc_pc,
                                dead: false,
                            });
                            new_insts.push(dp_id);
                            let len_id = InstId(hir.insts.len() as u32);
                            let len_v = ValId(hir.val_to_inst.len() as u32);
                            hir.val_to_inst.push(len_id);
                            hir.insts.push(crate::hir::HirInst {
                                id: len_id,
                                val: len_v,
                                ty: crate::hir::ValueType::i32_range(0, i32::MAX),
                                op: HirOp::ArrOrTaLen(ta),
                                bc_pc: inst.bc_pc,
                                dead: false,
                            });
                            new_insts.push(len_id);
                            (dp_v, len_v)
                        });
                        let gb_id = InstId(hir.insts.len() as u32);
                        let gb_val = ValId(hir.val_to_inst.len() as u32);
                        hir.val_to_inst.push(gb_id);
                        hir.insts.push(crate::hir::HirInst {
                            id: gb_id,
                            val: gb_val,
                            ty: crate::hir::ValueType::VOID,
                            op: HirOp::GuardBounds { idx, len, deopt },
                            bc_pc: inst.bc_pc,
                            dead: false,
                        });
                        new_insts.push(gb_id);
                        hir.insts[id.0 as usize].op = HirOp::StoreTaElemFast {
                            data_ptr: dp,
                            idx,
                            val,
                            kind,
                            deopt,
                        };
                        new_insts.push(id);
                    }
                    _ => new_insts.push(id),
                }
            }
            pos = b;
        }
        while pos < inst_ids.len() {
            new_insts.push(inst_ids[pos]);
            pos += 1;
        }
        hir.blocks[bi].insts = new_insts;
    }
}
