//! Field-to-field DBM summaries & scalar-guard-conditioned struct-return summaries (`LLP 0020.028 §2`).
//!
//! Factored from `verify_summary.rs` to keep every file well under the 1,500-line cap.
//!
//! @ref LLP 0020.028#22-general-scalar-keyed-conditioned-summaries-inside-linfactstore-verify_summary_condrs — conditioned struct summaries

use std::collections::{BTreeMap, BTreeSet};

use crate::ir::*;
use crate::types::Ty;
use crate::verify_dbm::{Dbm, SUMMARY_UNBOUNDED};
use crate::verify_farkas::{CondImplication, LinFactStore};
use crate::verify_summary::{ExitReturnState, FnSummary, check_call_requires, join_var_minus_var};
use crate::verify_t1::FnVarMap;
use crate::verify_t1_eval::eval_lin_expr;

/// Per-field relational bounds proved over all return paths where a guard field can equal a constant.
#[derive(Clone, Debug, Default)]
pub struct CondFieldSummary {
    pub field_bounds: BTreeMap<usize, (i128, i128)>,
    pub field_rel_params: BTreeMap<usize, Vec<(usize, i128, i128)>>,
    pub field_rel_lens: BTreeMap<usize, Vec<(usize, i128, i128)>>,
}

impl CondFieldSummary {
    fn is_empty(&self) -> bool {
        self.field_bounds.is_empty()
            && self.field_rel_params.is_empty()
            && self.field_rel_lens.is_empty()
    }
}

/// Extract unconditional field-to-field DBM differences `(fi_a, fi_b, lo_off, hi_off)` meaning
/// `lo_off <= (result.fi_a - result.fi_b) <= hi_off` across all reachable return paths.
///
/// With `Ty::Bool` struct fields tracked as `0..=1`, this immediately proves relations such as
/// `ok - index <= 1` for `slotAlloc` (`index = -1` when `ok = 0`, `index >= 0` when `ok = 1`).
pub(crate) fn extract_struct_field_rel_fields(
    exits: &[ExitReturnState],
    vmap: &FnVarMap,
) -> Vec<(usize, usize, i128, i128)> {
    let fields: Vec<(usize, usize)> = vmap
        .result_field_vars
        .iter()
        .map(|(&fi, &rv)| (fi, rv))
        .collect();
    let mut out = Vec::new();
    for i in 0..fields.len() {
        let (fi_a, rv_a) = fields[i];
        for &(fi_b, rv_b) in &fields[(i + 1)..] {
            if let Some((lo_off, hi_off)) = join_var_minus_var(exits, rv_a, rv_b)
                && (lo_off > -SUMMARY_UNBOUNDED / 2 || hi_off < SUMMARY_UNBOUNDED / 2)
            {
                out.push((fi_a, fi_b, lo_off, hi_off));
            }
        }
    }
    out
}

/// Extract scalar-guard-conditioned struct-return summaries keyed by `(guard_field_idx, guard_val)`.
///
/// **Over-approximation soundness invariant:** the partition for `(gf, c)` includes EVERY
/// non-bottom exit where `c` lies inside `dbm.bounds(gv)` (including unbounded or ambiguous
/// `[0, 1]` exits). Ambiguous exits are NEVER dropped.
#[allow(clippy::too_many_arguments)]
pub(crate) fn extract_cond_struct_summaries(
    func: &Function,
    exits: &[ExitReturnState],
    vmap: &FnVarMap,
    uncond_bounds: &BTreeMap<usize, (i128, i128)>,
    uncond_params: &BTreeMap<usize, Vec<(usize, i128, i128)>>,
    uncond_lens: &BTreeMap<usize, Vec<(usize, i128, i128)>>,
    assigned: &BTreeSet<LocalId>,
) -> BTreeMap<(usize, i128), CondFieldSummary> {
    let mut out = BTreeMap::new();
    let Ty::Struct(_sid) = func.ret_ty else {
        return out;
    };
    let live_exits: Vec<&ExitReturnState> =
        exits.iter().filter(|(d, _, _)| !d.is_bottom()).collect();
    if live_exits.len() < 2 {
        return out;
    }

    // Collect candidate `(guard_field_idx, const_val)` pairs pinned on at least one live exit
    // and NOT identically pinned on all live exits.
    let mut candidates: Vec<(usize, usize, i128)> = Vec::new();
    for (&gf, &gv) in &vmap.result_field_vars {
        let mut pinned_vals = BTreeSet::new();
        for (dbm, _, _) in &live_exits {
            if let (Some(lo), Some(hi)) = dbm.bounds(gv)
                && lo == hi
                && (-16..=64).contains(&lo)
            {
                pinned_vals.insert(lo);
            }
        }
        for c in pinned_vals {
            let all_pinned = live_exits
                .iter()
                .all(|(d, _, _)| d.bounds(gv) == (Some(c), Some(c)));
            if !all_pinned {
                candidates.push((gf, gv, c));
            }
        }
    }

    for (gf, gv, c) in candidates {
        // Sound over-approximation: keep EVERY live exit where `gv == c` is feasible!
        let part: Vec<ExitReturnState> = live_exits
            .iter()
            .filter(|(d, _, _)| {
                let (lo, hi) = d.bounds(gv);
                lo.is_none_or(|l| l <= c) && hi.is_none_or(|h| c <= h)
            })
            .map(|e| (*e).clone())
            .collect();
        if part.is_empty() || part.len() == live_exits.len() {
            continue;
        }

        let mut csum = CondFieldSummary::default();
        for (&fi, &rv) in &vmap.result_field_vars {
            if fi == gf {
                continue;
            }
            // 1. Tighter scalar interval under guard `gf == c`.
            let mut acc_lo: Option<i128> = None;
            let mut acc_hi: Option<i128> = None;
            let mut all_ok = true;
            for (dbm, _, _) in &part {
                if let (Some(l), Some(h)) = dbm.bounds(rv) {
                    acc_lo = Some(acc_lo.map_or(l, |cur| cur.min(l)));
                    acc_hi = Some(acc_hi.map_or(h, |cur| cur.max(h)));
                } else {
                    all_ok = false;
                    break;
                }
            }
            if all_ok
                && let (Some(lo), Some(hi)) = (acc_lo, acc_hi)
            {
                let tighter = uncond_bounds
                    .get(&fi)
                    .is_none_or(|&(ulo, uhi)| lo > ulo || hi < uhi);
                if tighter {
                    csum.field_bounds.insert(fi, (lo, hi));
                }
            }

            // 2. Tighter relational bounds against integer params & buffer lengths.
            let mut f_rel_params = Vec::new();
            let mut f_rel_lens = Vec::new();
            for (pi, &pid) in func.params.iter().enumerate() {
                let decl = &func.locals[pid.0 as usize];
                if decl.ty.is_int() {
                    let pv = if assigned.contains(&pid) {
                        vmap.old_local_var.get(&pid).copied()
                    } else {
                        vmap.local_var.get(&pid).copied()
                    };
                    if let Some(pvar) = pv
                        && let Some((lo_off, hi_off)) = join_var_minus_var(&part, rv, pvar)
                        && (lo_off > -SUMMARY_UNBOUNDED / 2 || hi_off < SUMMARY_UNBOUNDED / 2)
                    {
                        let tighter = uncond_params
                            .get(&fi)
                            .and_then(|v| v.iter().find(|&&(p, _, _)| p == pi))
                            .is_none_or(|&(_, ulo, uhi)| lo_off > ulo || hi_off < uhi);
                        if tighter {
                            f_rel_params.push((pi, lo_off, hi_off));
                        }
                    }
                } else if decl.ty.is_buffer()
                    && !assigned.contains(&pid)
                    && let Some(&lvar) = vmap.len_var.get(&BufRef::Local(pid))
                    && let Some((lo_off, hi_off)) = join_var_minus_var(&part, rv, lvar)
                    && (lo_off > -SUMMARY_UNBOUNDED / 2 || hi_off < SUMMARY_UNBOUNDED / 2)
                {
                    let tighter = uncond_lens
                        .get(&fi)
                        .and_then(|v| v.iter().find(|&&(p, _, _)| p == pi))
                        .is_none_or(|&(_, ulo, uhi)| lo_off > ulo || hi_off < uhi);
                    if tighter {
                        f_rel_lens.push((pi, lo_off, hi_off));
                    }
                }
            }
            if !f_rel_params.is_empty() {
                csum.field_rel_params.insert(fi, f_rel_params);
            }
            if !f_rel_lens.is_empty() {
                csum.field_rel_lens.insert(fi, f_rel_lens);
            }
        }
        if !csum.is_empty() {
            out.insert((gf, c), csum);
        }
    }
    out
}

/// Instantiate unconditional field-field DBM diffs and conditioned `LinFactStore` implications for
/// `dst_local = callee(args...)`, using `pre_state` (captured before `dst_local` was updated) so
/// `requires` and argument linear expressions are evaluated soundly while strictly excluding
/// `dst_fv_set` from `rel_var` (preventing self-referential corruption on `a = advance(a.index)`).
pub(crate) fn instantiate_cond_struct_summary(
    pre_state: &Dbm,
    state: &mut Dbm,
    facts: &mut LinFactStore,
    dst_local: LocalId,
    summary: &FnSummary,
    args: &[Expr],
    vmap: &FnVarMap,
) {
    if pre_state.is_bottom() || state.is_bottom() {
        return;
    }
    if summary.ret_field_rel_fields.is_empty() && summary.ret_field_cond_summaries.is_empty() {
        return;
    }
    if !summary.requires_clauses.is_empty()
        && !check_call_requires(pre_state, summary, args, vmap)
            .iter()
            .all(|(ok, _)| *ok)
    {
        return;
    }

    let field_to_var: BTreeMap<usize, usize> = vmap
        .struct_field_var
        .iter()
        .filter_map(|(&(l, fi), &fv)| (l == dst_local).then_some((fi, fv)))
        .collect();
    if field_to_var.is_empty() {
        return;
    }
    let dst_fv_set: BTreeSet<usize> = field_to_var.values().copied().collect();

    // 1. Apply unconditional field-to-field DBM diffs directly into `state`.
    let mut added_diff = false;
    for &(fi_a, fi_b, lo_off, hi_off) in &summary.ret_field_rel_fields {
        if let (Some(&va), Some(&vb)) = (field_to_var.get(&fi_a), field_to_var.get(&fi_b)) {
            if hi_off < SUMMARY_UNBOUNDED / 2 {
                state.add_diff(va, vb, hi_off);
                added_diff = true;
            }
            if lo_off > -SUMMARY_UNBOUNDED / 2 {
                state.add_diff(vb, va, -lo_off);
                added_diff = true;
            }
        }
    }
    if added_diff {
        state.close_canonical();
    }

    // 2. Record conditioned implications inside `LinFactStore::cond_facts` (automatically inheriting
    //    every `kill_var`, `kill_vars`, `intersect`, loop, and `ValueArray` havoc path!).
    let skip_va_rel = args.iter().any(|a| {
        matches!(a.ty, Ty::ValueArray(_)) || crate::verify_v010::expr_has_va_havoc(a)
    });
    for (&(gf, gval), csum) in &summary.ret_field_cond_summaries {
        let Some(&gv) = field_to_var.get(&gf) else {
            continue;
        };
        for (&fi, &(lo, hi)) in &csum.field_bounds {
            if let Some(&tv) = field_to_var.get(&fi) {
                facts.add_cond_fact(CondImplication {
                    guard_var: gv,
                    guard_val: gval,
                    target_var: tv,
                    rel_var: None,
                    lo,
                    hi,
                });
            }
        }
        if skip_va_rel {
            continue;
        }
        for (&fi, rels) in &csum.field_rel_params {
            let Some(&tv) = field_to_var.get(&fi) else {
                continue;
            };
            for &(pi, lo_off, hi_off) in rels {
                if let Some(arg) = args.get(pi)
                    && let Some(lv) = eval_lin_expr(arg, pre_state, vmap)
                    && lv.var != 0
                    && !dst_fv_set.contains(&lv.var)
                    && !vmap.global_va_len_vars.contains(&lv.var)
                    && !vmap.param_va_len_vars.contains(&lv.var)
                {
                    let eff_lo = if lo_off > -SUMMARY_UNBOUNDED / 2 {
                        lo_off.saturating_add(lv.off)
                    } else {
                        -SUMMARY_UNBOUNDED
                    };
                    let eff_hi = if hi_off < SUMMARY_UNBOUNDED / 2 {
                        hi_off.saturating_add(lv.off)
                    } else {
                        SUMMARY_UNBOUNDED
                    };
                    facts.add_cond_fact(CondImplication {
                        guard_var: gv,
                        guard_val: gval,
                        target_var: tv,
                        rel_var: Some(lv.var),
                        lo: eff_lo,
                        hi: eff_hi,
                    });
                }
            }
        }
        for (&fi, lrels) in &csum.field_rel_lens {
            let Some(&tv) = field_to_var.get(&fi) else {
                continue;
            };
            for &(pi, lo_off, hi_off) in lrels {
                if let Some(arg) = args.get(pi)
                    && !matches!(arg.ty, Ty::ValueArray(_))
                {
                    let bref = match arg.kind {
                        ExprKind::Local(l) => Some(BufRef::Local(l)),
                        ExprKind::Global(g) => Some(BufRef::Global(g)),
                        _ => None,
                    };
                    if let Some(br) = bref
                        && let Some(&lvar) = vmap.len_var.get(&br)
                        && !dst_fv_set.contains(&lvar)
                        && !vmap.global_va_len_vars.contains(&lvar)
                        && !vmap.param_va_len_vars.contains(&lvar)
                    {
                        facts.add_cond_fact(CondImplication {
                            guard_var: gv,
                            guard_val: gval,
                            target_var: tv,
                            rel_var: Some(lvar),
                            lo: lo_off,
                            hi: hi_off,
                        });
                    }
                }
            }
        }
    }
}
