//! Loop fixpoint inference, user `invariant(...)` induction, termination checking,
//! and template Houdini for `verify_t1.rs` (split to keep files well under 1,500 lines).

use std::collections::BTreeSet;

use crate::certify_scan::has_any_checked_indexing_stmts;
use crate::diag::DiagBag;
use crate::ir::*;
use crate::repair_packet::run_template_houdini;
use crate::types::Ty;
use crate::verify_dbm::Dbm;
use crate::verify_farkas::LinFactStore;
use crate::verify_ranged::strengthen_ranged_locals;
use crate::verify_summary::{
    FnSummary, leading_loop_invariants, prove_while_decreases,
    try_strengthen_with_user_invariants,
};
use crate::verify_t1::{FlowOut, FnVarMap, FnVerifier, LinVal, LoopWitness, ObligationStatus};
use crate::verify_t1_eval::*;

/// Read-only simulation helper for `verify_summary::prove_while_decreases`.
pub(crate) fn sim_step_stmts(
    stmts: &mut [Stmt],
    state: Dbm,
    facts: &mut LinFactStore,
    vmap: &FnVarMap,
    diags: &mut DiagBag,
    fn_summaries: &mut [FnSummary],
) -> (Dbm, Dbm) {
    let mut dummy_obs = Vec::new();
    let mut dummy_wit = Vec::new();
    let mut dummy_rp = Vec::new();
    let mut dummy_lf = Vec::new();
    let mut dummy_fc = Vec::new();
    let mut dummy_unp = false;
    let mut sim = FnVerifier {
        fn_name: "",
        ret_ty: Ty::Void,
        ret_range: None,
        local_ranges: &[],
        local_names: &[],
        struct_field_ranges: &[],
        vmap,
        diags,
        obligations: &mut dummy_obs,
        loop_witnesses: &mut dummy_wit,
        repair_packets: &mut dummy_rp,
        line_facts: &mut dummy_lf,
        farkas_certs: &mut dummy_fc,
        facts: facts.clone(),
        recorded_lines: BTreeSet::new(),
        fn_summaries,
        unproved_while: &mut dummy_unp,
        ob_seq: 0,
        discharge: false,
        houdini_hints: Vec::new(),
        packet_meta: None,
        cur_stmt_span: 0,
        cur_stmt_in_block: false,
        in_loop: false,
        loop_body_open_brace_end: None,
        caller_depends_on_requires: false,
        has_opaque_branch: false,
    };
    let o = sim.exec_stmts(stmts, state);
    *facts = sim.facts;
    (o.normal, o.continues)
}

pub(crate) fn sim_step_stmt(
    stmt: &mut Stmt,
    state: Dbm,
    facts: &mut LinFactStore,
    vmap: &FnVarMap,
    diags: &mut DiagBag,
    fn_summaries: &mut [FnSummary],
) -> (Dbm, Dbm) {
    let mut dummy_obs = Vec::new();
    let mut dummy_wit = Vec::new();
    let mut dummy_rp = Vec::new();
    let mut dummy_lf = Vec::new();
    let mut dummy_fc = Vec::new();
    let mut dummy_unp = false;
    let mut sim = FnVerifier {
        fn_name: "",
        ret_ty: Ty::Void,
        ret_range: None,
        local_ranges: &[],
        local_names: &[],
        struct_field_ranges: &[],
        vmap,
        diags,
        obligations: &mut dummy_obs,
        loop_witnesses: &mut dummy_wit,
        repair_packets: &mut dummy_rp,
        line_facts: &mut dummy_lf,
        farkas_certs: &mut dummy_fc,
        facts: facts.clone(),
        recorded_lines: BTreeSet::new(),
        fn_summaries,
        unproved_while: &mut dummy_unp,
        ob_seq: 0,
        discharge: false,
        houdini_hints: Vec::new(),
        packet_meta: None,
        cur_stmt_span: 0,
        cur_stmt_in_block: false,
        in_loop: false,
        loop_body_open_brace_end: None,
        caller_depends_on_requires: false,
        has_opaque_branch: false,
    };
    let o = sim.exec_stmt(stmt, state);
    *facts = sim.facts;
    (o.normal, o.continues)
}

impl<'a> FnVerifier<'a> {
    pub(crate) fn havoc_va_target(&mut self, state: &mut Dbm, arr: &Expr, exact_zero: bool) {
        crate::verify_v010::havoc_va_expr_direct(state, arr, self.vmap, exact_zero);
        match arr.kind {
            ExprKind::Local(l) => {
                if let Some(&lv) = self.vmap.len_var.get(&BufRef::Local(l)) {
                    self.facts.kill_var(lv);
                    if self.vmap.param_va_len_vars.contains(&lv) {
                        for &glv in &self.vmap.global_va_len_vars {
                            self.facts.kill_var(glv);
                        }
                        for &plv in &self.vmap.param_va_len_vars {
                            self.facts.kill_var(plv);
                        }
                    }
                }
            }
            ExprKind::Global(g) => {
                if let Some(&lv) = self.vmap.len_var.get(&BufRef::Global(g)) {
                    self.facts.kill_var(lv);
                }
                for &plv in &self.vmap.param_va_len_vars {
                    self.facts.kill_var(plv);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn exec_switch_union(
        &mut self,
        scrutinee: LocalId,
        arms: &mut [UnionSwitchArm],
        default_body: &mut [Stmt],
        has_default: bool,
        state: Dbm,
    ) -> FlowOut {
        let n = self.vmap.n();
        let mut normal = Dbm::bottom(n);
        let breaks = Dbm::bottom(n);
        let mut continues = Dbm::bottom(n);
        let mut returns = Vec::new();
        let base_facts = self.facts.clone();
        let mut merged_facts: Option<LinFactStore> = None;
        let prev_in_block = self.cur_stmt_in_block;
        self.cur_stmt_in_block = false;
        let mut pending_fallthrough: Option<Dbm> = None;
        let mut pending_facts: Option<LinFactStore> = None;
        for a in arms {
            let mut arm_s = state.clone();
            if let Some(&tv) = self.vmap.union_tag_var.get(&scrutinee) {
                arm_s.add_range(tv, a.tag as i128, a.tag as i128);
            }
            let mut arm_facts = base_facts.clone();
            if let Some(ft) = pending_fallthrough.take() {
                arm_s = join_preserving_union_arms(&arm_s, &ft, self.vmap);
                arm_facts = crate::verify_t1::join_opt_facts(Some(arm_facts), pending_facts.take())
                    .unwrap_or_default();
            }
            if a.body.is_empty() {
                pending_fallthrough = Some(arm_s);
                pending_facts = Some(arm_facts);
                continue;
            }
            self.facts = arm_facts;
            let o = self.exec_stmts(&mut a.body, arm_s);
            let arm_exit = o.normal.join(&o.breaks);
            if !o.normal.is_bottom() {
                merged_facts = crate::verify_t1::join_opt_facts(merged_facts, Some(self.facts.clone()));
            }
            if !o.breaks.is_bottom() {
                merged_facts = crate::verify_t1::join_opt_facts(
                    merged_facts,
                    Some(o.break_facts.unwrap_or_default()),
                );
            }
            normal = join_preserving_union_arms(&normal, &arm_exit, self.vmap);
            continues = continues.join(&o.continues);
            returns.extend(o.returns);
        }
        if has_default || !default_body.is_empty() || pending_fallthrough.is_some() {
            let mut def_s = state;
            let mut def_facts = base_facts.clone();
            if let Some(ft) = pending_fallthrough.take() {
                def_s = join_preserving_union_arms(&def_s, &ft, self.vmap);
                def_facts = crate::verify_t1::join_opt_facts(Some(def_facts), pending_facts.take())
                    .unwrap_or_default();
            }
            self.facts = def_facts;
            let o = if default_body.is_empty() {
                FlowOut::normal(def_s)
            } else {
                self.exec_stmts(default_body, def_s)
            };
            let arm_exit = o.normal.join(&o.breaks);
            if !o.normal.is_bottom() {
                merged_facts = crate::verify_t1::join_opt_facts(merged_facts, Some(self.facts.clone()));
            }
            if !o.breaks.is_bottom() {
                merged_facts = crate::verify_t1::join_opt_facts(
                    merged_facts,
                    Some(o.break_facts.unwrap_or_default()),
                );
            }
            normal = normal.join(&arm_exit);
            continues = continues.join(&o.continues);
            returns.extend(o.returns);
        }
        self.cur_stmt_in_block = prev_in_block;
        self.facts = merged_facts.unwrap_or(base_facts);
        FlowOut {
            normal,
            breaks,
            break_facts: None,
            continues,
            returns,
        }
    }

    pub(crate) fn exec_switch_int(
        &mut self,
        scrutinee: &mut Expr,
        arms: &mut [(i32, Vec<Stmt>)],
        default_body: &mut [Stmt],
        exhaustive_proved: &mut bool,
        mut state: Dbm,
    ) -> FlowOut {
        let n = self.vmap.n();
        self.check_expr(scrutinee, &mut state);
        let s_lin = eval_lin_expr(scrutinee, &state, self.vmap);
        let s_iv = eval_interval(scrutinee, &state, self.vmap);
        let mut normal = Dbm::bottom(n);
        let mut continues = Dbm::bottom(n);
        let mut returns = Vec::new();
        let base_facts = self.facts.clone();
        let mut merged_facts: Option<LinFactStore> = None;
        let prev_in_block = self.cur_stmt_in_block;
        self.cur_stmt_in_block = false;
        let mut pending_fallthrough: Option<Dbm> = None;
        let mut pending_facts: Option<LinFactStore> = None;
        let mut arm_tags: BTreeSet<i32> = BTreeSet::new();
        for (tag, body) in arms {
            arm_tags.insert(*tag);
            let mut arm_s = state.clone();
            if let Some(lv) = s_lin
                && lv.var != 0
            {
                let target = (*tag as i128) - lv.off;
                arm_s.add_range(lv.var, target, target);
                base_facts.materialize_cond_facts(&mut arm_s);
            }
            let mut arm_facts = base_facts.clone();
            if let Some(ft) = pending_fallthrough.take() {
                arm_s = arm_s.join(&ft);
                arm_facts = crate::verify_t1::join_opt_facts(Some(arm_facts), pending_facts.take())
                    .unwrap_or_default();
            }
            // Empty `case X:` falls directly into the next case or `default` (matching check_stmt/emit_c/emit_js).
            if body.is_empty() {
                pending_fallthrough = Some(arm_s);
                pending_facts = Some(arm_facts);
                continue;
            }
            self.facts = arm_facts;
            let o = self.exec_stmts(body, arm_s);
            let arm_exit = o.normal.join(&o.breaks);
            if !o.normal.is_bottom() {
                merged_facts = crate::verify_t1::join_opt_facts(merged_facts, Some(self.facts.clone()));
            }
            if !o.breaks.is_bottom() {
                merged_facts = crate::verify_t1::join_opt_facts(
                    merged_facts,
                    Some(o.break_facts.unwrap_or_default()),
                );
            }
            normal = normal.join(&arm_exit);
            continues = continues.join(&o.continues);
            returns.extend(o.returns);
        }
        let is_exhaustive = default_body.is_empty()
            && pending_fallthrough.is_none()
            && !state.is_bottom()
            && s_iv.is_some_and(|(lo, hi)| {
                lo <= hi
                    && hi - lo <= 1024
                    && (lo..=hi).all(|v| i32::try_from(v).is_ok_and(|k| arm_tags.contains(&k)))
            });
        if is_exhaustive && self.discharge {
            *exhaustive_proved = true;
        }
        let mut def_s = if is_exhaustive {
            Dbm::bottom(n)
        } else {
            state
        };
        let mut def_facts = base_facts.clone();
        if let Some(ft) = pending_fallthrough.take() {
            def_s = def_s.join(&ft);
            def_facts = crate::verify_t1::join_opt_facts(Some(def_facts), pending_facts.take())
                .unwrap_or_default();
        }
        self.facts = def_facts;
        let o_def = if default_body.is_empty() {
            FlowOut::normal(def_s)
        } else {
            self.exec_stmts(default_body, def_s)
        };
        let def_exit = o_def.normal.join(&o_def.breaks);
        if !o_def.normal.is_bottom() {
            merged_facts = crate::verify_t1::join_opt_facts(merged_facts, Some(self.facts.clone()));
        }
        if !o_def.breaks.is_bottom() {
            merged_facts = crate::verify_t1::join_opt_facts(
                merged_facts,
                Some(o_def.break_facts.unwrap_or_default()),
            );
        }
        self.cur_stmt_in_block = prev_in_block;
        self.facts = merged_facts.unwrap_or(base_facts);
        normal = normal.join(&def_exit);
        continues = continues.join(&o_def.continues);
        returns.extend(o_def.returns);
        FlowOut {
            normal,
            breaks: Dbm::bottom(n),
            break_facts: None,
            continues,
            returns,
        }
    }

    pub(crate) fn exec_counted_for(&mut self, cf: &mut CountedFor, mut entry: Dbm) -> FlowOut {
        self.check_expr(&mut cf.init, &mut entry);
        self.check_expr(&mut cf.limit, &mut entry);
        apply_assign(&mut entry, cf.iv, &cf.init, self.vmap);

        let raw_lim_lin = eval_lin_expr(&cf.limit, &entry, self.vmap);
        let lim_iv = eval_interval(&cf.limit, &entry, self.vmap);
        let mut snap_affine_var: Option<usize> = None;

        // Snapshot `cf.limit` into an immutable entry DBM variable matching C/JS `const lim = ...;`!
        // Also bridge multi-variable non-wrapping affine limits (e.g. `end - start`, `buf.length - off`)
        // into `LinFactStore` so Farkas proves `start + i < end <= buf.length` (`LLP 0020.028 §3.1`).
        // @ref LLP 0020.028#31-counted-for-affine-limit-bridging-verify_t1_loopsrs — affine counted-for limits
        let lim_lin = if let Some(&snap_v) = self.vmap.for_lim_var.get(&cf.span) {
            if let Some(rl) = raw_lim_lin {
                if rl.var == 0 {
                    entry.assign_const(snap_v, rl.off);
                } else {
                    entry.assign_var_plus_const(snap_v, rl.var, rl.off);
                }
                Some(LinVal { var: snap_v, off: 0 })
            } else if let Some(lim_form) =
                crate::verify_farkas::eval_lin_form(&cf.limit, &self.facts, &entry, self.vmap)
                && !lim_form.coeffs.is_empty()
                && lim_form.coeffs.len() <= 8
                && !lim_form.coeffs.contains_key(&snap_v)
                && self
                    .vmap
                    .local_var
                    .get(&cf.iv)
                    .is_none_or(|iv_v| !lim_form.coeffs.contains_key(iv_v))
            {
                if let Some((lo, hi)) = lim_iv {
                    entry.assign_interval(snap_v, Some(lo), Some(hi));
                }
                self.facts.kill_var(snap_v);
                self.facts.equalities.insert(snap_v, lim_form.clone());
                let mut pos = lim_form.coeffs.clone();
                pos.insert(snap_v, -1);
                self.facts.add_fact(crate::verify_farkas::LinIneq::from_terms(
                    pos,
                    -lim_form.constant,
                ));
                let mut neg: std::collections::BTreeMap<usize, i128> =
                    lim_form.coeffs.iter().map(|(&k, &v)| (k, -v)).collect();
                neg.insert(snap_v, 1);
                self.facts.add_fact(crate::verify_farkas::LinIneq::from_terms(
                    neg,
                    lim_form.constant,
                ));
                snap_affine_var = Some(snap_v);
                Some(LinVal { var: snap_v, off: 0 })
            } else if let Some((lo, hi)) = lim_iv {
                entry.assign_interval(snap_v, Some(lo), Some(hi));
                Some(LinVal { var: snap_v, off: 0 })
            } else {
                None
            }
        } else {
            raw_lim_lin
        };

        let assume_for_cond = |st: &Dbm, want_true: bool| -> Dbm {
            let Some(&iv_v) = self.vmap.local_var.get(&cf.iv) else {
                return st.clone();
            };
            let mut d = st.clone();
            let op = if cf.step > 0 {
                if cf.inclusive {
                    if want_true { BinOp::Le } else { BinOp::Gt }
                } else if want_true {
                    BinOp::Lt
                } else {
                    BinOp::Ge
                }
            } else if cf.inclusive {
                if want_true { BinOp::Ge } else { BinOp::Lt }
            } else if want_true {
                BinOp::Gt
            } else {
                BinOp::Le
            };
            let lhs = LinVal { var: iv_v, off: 0 };
            if let Some(rhs) = lim_lin {
                add_lin_cmp(&mut d, op, lhs, rhs);
            } else if let Some((lo, hi)) = lim_iv {
                match op {
                    BinOp::Lt => d.add_upper(iv_v, hi - 1),
                    BinOp::Le => d.add_upper(iv_v, hi),
                    BinOp::Gt => d.add_lower(iv_v, lo + 1),
                    BinOp::Ge => d.add_lower(iv_v, lo),
                    _ => {}
                }
            }
            d
        };

        let step_body_once =
            |body: &mut [Stmt],
             st: &Dbm,
             vmap: &FnVarMap,
             diags: &mut DiagBag,
             summaries: &mut [FnSummary]|
             -> FlowOut {
                let mut dummy_obs = Vec::new();
                let mut dummy_wit = Vec::new();
                let mut dummy_rp = Vec::new();
                let mut dummy_lf = Vec::new();
                let mut dummy_fc = Vec::new();
                let mut dummy_unp = false;
                let mut sim = FnVerifier {
                    fn_name: "",
                    ret_ty: Ty::Void,
                    ret_range: None,
                    local_ranges: &[],
                    local_names: &[],
                    struct_field_ranges: &[],
                    vmap,
                    diags,
                    obligations: &mut dummy_obs,
                    loop_witnesses: &mut dummy_wit,
                    repair_packets: &mut dummy_rp,
                    line_facts: &mut dummy_lf,
                    farkas_certs: &mut dummy_fc,
                    facts: LinFactStore::default(),
                    recorded_lines: BTreeSet::new(),
                    fn_summaries: summaries,
                    unproved_while: &mut dummy_unp,
                    ob_seq: 0,
                    discharge: false,
                    houdini_hints: Vec::new(),
                    packet_meta: None,
                    cur_stmt_span: 0,
                    cur_stmt_in_block: false,
                    in_loop: false,
                    loop_body_open_brace_end: None,
                    caller_depends_on_requires: false,
        has_opaque_branch: false,
                };
                let b_in = assume_for_cond(st, true);
                let mut out = sim.exec_stmts(body, b_in);
                let mut back = out.normal.join(&out.continues);
                if let Some(&iv_v) = vmap.local_var.get(&cf.iv) {
                    back.assign_var_plus_const(iv_v, iv_v, cf.step as i128);
                }
                out.normal = back;
                out
            };

        // 1. Fixpoint inference (Miné 2006).
        let mut inv = entry.clone();
        for iter in 0..20 {
            let inv_c = inv.closed();
            let out = step_body_once(&mut cf.body, &inv_c, self.vmap, self.diags, self.fn_summaries);
            let next = entry.join(&out.normal);
            if next.le(&inv) {
                break;
            }
            inv = if iter < 2 {
                next
            } else if iter < 12 {
                inv.widen(&next, &self.vmap.thresholds)
            } else {
                inv.widen(&next, &[])
            };
        }
        inv.close_canonical();
        for _ in 0..2 {
            let out = step_body_once(&mut cf.body, &inv, self.vmap, self.diags, self.fn_summaries);
            let cand = entry.join(&out.normal);
            if cand.le(&inv) {
                let verify =
                    step_body_once(&mut cf.body, &cand, self.vmap, self.diags, self.fn_summaries);
                if entry.le(&cand) && verify.normal.le(&cand) {
                    inv = cand;
                }
            }
        }

        // 2. Witness check + user-written `invariant(...)` inductive strengthening!
        let check_out = step_body_once(&mut cf.body, &inv, self.vmap, self.diags, self.fn_summaries);
        let mut inductive = entry.le(&inv) && check_out.normal.le(&inv);
        let mut safe_inv = if inductive {
            inv
        } else {
            let mut fallback = entry.clone();
            let mut modified = BTreeSet::new();
            modified.insert(cf.iv);
            collect_assigned_locals(&cf.body, &mut modified);
            let mut touched_param_va = false;
            for l in modified {
                if let Some(&lv) = self.vmap.len_var.get(&BufRef::Local(l))
                    && self.vmap.param_va_len_vars.contains(&lv)
                {
                    touched_param_va = true;
                }
                forget_local_dbm(&mut fallback, l, self.vmap);
            }
            if touched_param_va || crate::verify_v010::stmts_touch_global_va(&cf.body) {
                crate::verify_v010::havoc_all_global_va_lens(&mut fallback, self.vmap);
                crate::verify_v010::havoc_all_param_va_lens(&mut fallback, self.vmap);
            }
            fallback
        };
        let user_invs = leading_loop_invariants(&cf.body);
        if !user_invs.is_empty()
            && let Some(strengthened) = try_strengthen_with_user_invariants(
                &entry,
                &safe_inv,
                &user_invs,
                self.vmap,
                &mut |st| {
                    step_body_once(&mut cf.body, st, self.vmap, self.diags, self.fn_summaries)
                        .normal
                },
            )
        {
            safe_inv = strengthened;
            inductive = true;
        }
        if let Some(strengthened) = strengthen_ranged_locals(
            &entry,
            &safe_inv,
            self.local_ranges,
            self.vmap,
            &mut |st| {
                step_body_once(&mut cf.body, st, self.vmap, self.diags, self.fn_summaries).normal
            },
        ) {
            safe_inv = strengthened;
            inductive = true;
        }
        let prev_hints = std::mem::take(&mut self.houdini_hints);
        if self.discharge && has_any_checked_indexing_stmts(&cf.body) {
            self.houdini_hints = run_template_houdini(&entry, self.vmap, &mut |st| {
                step_body_once(&mut cf.body, st, self.vmap, self.diags, self.fn_summaries).normal
            });
        }

        // 3. Final verification & obligation discharge pass over body under `safe_inv ∧ cond`.
        // Preserve multi-variable linear facts over loop-unmodified variables across the loop!
        let mut loop_mod_locals = BTreeSet::new();
        loop_mod_locals.insert(cf.iv);
        collect_assigned_locals(&cf.body, &mut loop_mod_locals);
        let mut loop_mod_vars = BTreeSet::new();
        let mut loop_touched_param_va = false;
        for l in &loop_mod_locals {
            if let Some(&lv) = self.vmap.len_var.get(&BufRef::Local(*l))
                && self.vmap.param_va_len_vars.contains(&lv)
            {
                loop_touched_param_va = true;
            }
            collect_local_dbm_vars(*l, self.vmap, &mut loop_mod_vars);
        }
        if loop_touched_param_va || crate::verify_v010::stmts_touch_global_va(&cf.body) {
            for &glv in &self.vmap.global_va_len_vars {
                loop_mod_vars.insert(glv);
            }
            for &plv in &self.vmap.param_va_len_vars {
                loop_mod_vars.insert(plv);
            }
        }
        let mut loop_inv_facts = self.facts.clone();
        loop_inv_facts.kill_vars(&loop_mod_vars);
        let prev_facts = std::mem::replace(&mut self.facts, loop_inv_facts.clone());
        let _ = prev_facts;
        let prev_unp = *self.unproved_while;
        *self.unproved_while = false;
        let body_in = assume_for_cond(&safe_inv, true);
        let prev_in_loop = self.in_loop;
        let prev_in_block = self.cur_stmt_in_block;
        let prev_loop_brace = self.loop_body_open_brace_end;
        self.in_loop = true;
        self.cur_stmt_in_block = cf.body_open_brace_end.is_some();
        self.loop_body_open_brace_end = cf.body_open_brace_end;
        let body_out = self.exec_stmts(&mut cf.body, body_in);
        self.in_loop = prev_in_loop;
        self.cur_stmt_in_block = prev_in_block;
        self.loop_body_open_brace_end = prev_loop_brace;
        self.facts = loop_inv_facts;
        self.houdini_hints = prev_hints;
        let inner_unproved = *self.unproved_while;
        *self.unproved_while = prev_unp || inner_unproved;
        if self.discharge {
            let (line, col) = self.diags.line_col(cf.span);
            let inv_strs = safe_inv.format_invariants(&self.vmap.names);
            self.loop_witnesses.push(LoopWitness {
                file: self.diags.file().to_owned(),
                fn_name: self.fn_name.to_owned(),
                line,
                col,
                invariants: inv_strs,
                checked: inductive,
                decreases_proved: !inner_unproved,
            });
            cf.cert.bounds_eliminated = !has_any_checked_indexing_stmts(&cf.body);
            if cf.cert.hoisted_guard_proved.len() < cf.cert.hoisted_bufs.len() {
                cf.cert
                    .hoisted_guard_proved
                    .resize(cf.cert.hoisted_bufs.len(), false);
            }
            let init_lin = eval_lin_expr(&cf.init, &entry, self.vmap);
            let init_iv = eval_interval(&cf.init, &entry, self.vmap);
            for (idx, &bref) in cf.cert.hoisted_bufs.iter().enumerate() {
                let Some(&len_v) = self.vmap.len_var.get(&bref) else {
                    continue;
                };
                let max_off = cf.cert.hoisted_max_off.get(idx).copied().unwrap_or(0) as i128;
                let proved = if cf.step > 0 {
                    let extra = max_off + i128::from(cf.inclusive);
                    // Guarded by `init <= lim` (or `init < lim`), so `init >= 0` implies `lim >= 0` whenever the loop runs (`LLP 0020.013 §4.2`).
                    let nonneg = matches!(init_iv, Some((lo, _)) if lo >= 0);
                    let fits_len = lim_lin.is_some_and(|ll| {
                        entry
                            .diff_upper(ll.var, len_v)
                            .is_some_and(|d| d + ll.off + extra <= 0)
                            || (ll.var != 0
                                && crate::verify_farkas::prove_farkas(
                                    &self.facts,
                                    &entry,
                                    &crate::verify_farkas::LinIneq::from_terms(
                                        [(ll.var, 1), (len_v, -1)],
                                        -ll.off - extra,
                                    ),
                                )
                                .is_some())
                    });
                    nonneg && fits_len
                } else {
                    let extra = 1 + max_off;
                    let nonneg = matches!(init_iv, Some((lo, _)) if lo >= 0);
                    let fits_len = init_lin.is_some_and(|il| {
                        entry
                            .diff_upper(il.var, len_v)
                            .is_some_and(|d| d + il.off + extra <= 0)
                    });
                    nonneg && fits_len
                };
                if proved {
                    cf.cert.hoisted_guard_proved[idx] = true;
                }
            }
        }
        if let Some(sv) = snap_affine_var {
            self.facts.kill_var(sv);
        }
        let exit_normal = assume_for_cond(&safe_inv, false).join(&body_out.breaks);
        FlowOut {
            normal: exit_normal,
            breaks: Dbm::bottom(self.vmap.n()),
            break_facts: None,
            continues: Dbm::bottom(self.vmap.n()),
            returns: body_out.returns,
        }
    }

    pub(crate) fn exec_while(
        &mut self,
        cond: &mut Expr,
        body: &mut [Stmt],
        body_open_brace_end: Option<u32>,
        from_for_loop: bool,
        span: u32,
        entry: Dbm,
    ) -> FlowOut {
        // Compute loop-invariant linear facts upfront (`LLP 0026.002` §2.3) so fixpoint stepping,
        // user `invariant(...)` induction, and `decreases(...)` proofs all see unmodified facts.
        let mut loop_mod_locals = BTreeSet::new();
        collect_assigned_locals(body, &mut loop_mod_locals);
        collect_pushed_locals_expr(cond, &mut loop_mod_locals);
        let mut loop_mod_vars = BTreeSet::new();
        let mut loop_touched_param_va = false;
        for l in &loop_mod_locals {
            if let Some(&lv) = self.vmap.len_var.get(&BufRef::Local(*l))
                && self.vmap.param_va_len_vars.contains(&lv)
            {
                loop_touched_param_va = true;
            }
            collect_local_dbm_vars(*l, self.vmap, &mut loop_mod_vars);
        }
        if loop_touched_param_va
            || crate::verify_v010::stmts_touch_global_va(body)
            || crate::verify_v010::expr_touches_global_va(cond)
        {
            for &glv in &self.vmap.global_va_len_vars {
                loop_mod_vars.insert(glv);
            }
            for &plv in &self.vmap.param_va_len_vars {
                loop_mod_vars.insert(plv);
            }
        }
        let mut loop_inv_facts = self.facts.clone();
        loop_inv_facts.kill_vars(&loop_mod_vars);

        let step_once =
            |body: &mut [Stmt],
             cond: &Expr,
             st: &Dbm,
             inv_facts: &LinFactStore,
             vmap: &FnVarMap,
             diags: &mut DiagBag,
             summaries: &mut [FnSummary]|
             -> FlowOut {
                let mut dummy_obs = Vec::new();
                let mut dummy_wit = Vec::new();
                let mut dummy_rp = Vec::new();
                let mut dummy_lf = Vec::new();
                let mut dummy_fc = Vec::new();
                let mut dummy_unp = false;
                let mut cond_st = st.clone();
                havoc_push_effects(&mut cond_st, cond, vmap);
                let b_in = crate::verify_v010::refine_cond_after_havoc(&cond_st, cond, true, vmap);
                let mut sim_facts = inv_facts.clone();
                sim_facts.refine_cond(cond, true, &b_in, vmap);
                let mut sim = FnVerifier {
                    fn_name: "",
                    ret_ty: Ty::Void,
                    ret_range: None,
                    local_ranges: &[],
                    local_names: &[],
                    struct_field_ranges: &[],
                    vmap,
                    diags,
                    obligations: &mut dummy_obs,
                    loop_witnesses: &mut dummy_wit,
                    repair_packets: &mut dummy_rp,
                    line_facts: &mut dummy_lf,
                    farkas_certs: &mut dummy_fc,
                    facts: sim_facts,
                    recorded_lines: BTreeSet::new(),
                    fn_summaries: summaries,
                    unproved_while: &mut dummy_unp,
                    ob_seq: 0,
                    discharge: false,
                    houdini_hints: Vec::new(),
                    packet_meta: None,
                    cur_stmt_span: 0,
                    cur_stmt_in_block: false,
                    in_loop: false,
                    loop_body_open_brace_end: None,
                    caller_depends_on_requires: false,
                    has_opaque_branch: false,
                };
                let mut out = sim.exec_stmts(body, b_in);
                out.normal = out.normal.join(&out.continues);
                out
            };

        let mut inv = entry.clone();
        for iter in 0..20 {
            let inv_c = inv.closed();
            let out = step_once(body, cond, &inv_c, &loop_inv_facts, self.vmap, self.diags, self.fn_summaries);
            let next = entry.join(&out.normal);
            if next.le(&inv) {
                break;
            }
            inv = if iter < 2 {
                next
            } else if iter < 12 {
                inv.widen(&next, &self.vmap.thresholds)
            } else {
                inv.widen(&next, &[])
            };
        }
        inv.close_canonical();
        for _ in 0..2 {
            let out = step_once(body, cond, &inv, &loop_inv_facts, self.vmap, self.diags, self.fn_summaries);
            let cand = entry.join(&out.normal);
            if cand.le(&inv) {
                let verify =
                    step_once(body, cond, &cand, &loop_inv_facts, self.vmap, self.diags, self.fn_summaries);
                if entry.le(&cand) && verify.normal.le(&cand) {
                    inv = cand;
                }
            }
        }

        let check_out = step_once(body, cond, &inv, &loop_inv_facts, self.vmap, self.diags, self.fn_summaries);
        let mut inductive = entry.le(&inv) && check_out.normal.le(&inv);
        let mut safe_inv = if inductive {
            inv
        } else {
            let mut fallback = entry.clone();
            let mut modified = BTreeSet::new();
            collect_assigned_locals(body, &mut modified);
            collect_pushed_locals_expr(cond, &mut modified);
            let mut touched_param_va = false;
            for l in modified {
                if let Some(&lv) = self.vmap.len_var.get(&BufRef::Local(l))
                    && self.vmap.param_va_len_vars.contains(&lv)
                {
                    touched_param_va = true;
                }
                forget_local_dbm(&mut fallback, l, self.vmap);
            }
            if touched_param_va
                || crate::verify_v010::stmts_touch_global_va(body)
                || crate::verify_v010::expr_touches_global_va(cond)
            {
                crate::verify_v010::havoc_all_global_va_lens(&mut fallback, self.vmap);
                crate::verify_v010::havoc_all_param_va_lens(&mut fallback, self.vmap);
            }
            fallback
        };
        let user_invs = leading_loop_invariants(body);
        if !user_invs.is_empty()
            && let Some(strengthened) = try_strengthen_with_user_invariants(
                &entry,
                &safe_inv,
                &user_invs,
                self.vmap,
                &mut |st| {
                    step_once(body, cond, st, &loop_inv_facts, self.vmap, self.diags, self.fn_summaries).normal
                },
            )
        {
            safe_inv = strengthened;
            inductive = true;
        }
        if let Some(strengthened) = strengthen_ranged_locals(
            &entry,
            &safe_inv,
            self.local_ranges,
            self.vmap,
            &mut |st| {
                step_once(body, cond, st, &loop_inv_facts, self.vmap, self.diags, self.fn_summaries).normal
            },
        ) {
            safe_inv = strengthened;
            inductive = true;
        }

        let mut decreases_proved = false;
        let dec_exprs: Vec<(Expr, u32)> = body
            .iter()
            .filter_map(|s| match s {
                Stmt::Contract {
                    kind: ContractKind::Decreases,
                    cond: m,
                    span: ms,
                    ..
                } => Some((m.clone(), *ms)),
                _ => None,
            })
            .collect();
        if self.discharge {
            let body_in = refine_cond(&safe_inv, cond, true, self.vmap);
            let mut body_facts = loop_inv_facts.clone();
            body_facts.refine_cond(cond, true, &body_in, self.vmap);
            for (m_expr, m_span) in &dec_exprs {
                let proved = prove_while_decreases(
                    &body_in,
                    &body_facts,
                    cond,
                    m_expr,
                    body,
                    self.vmap,
                    self.diags,
                    self.fn_summaries,
                );
                let (line, col) = self.diags.line_col(*m_span);
                self.push_obligation(
                    "decreases",
                    line,
                    col,
                    if proved {
                        ObligationStatus::Proved
                    } else {
                        ObligationStatus::Residual
                    },
                    "while termination measure",
                    if proved { "dbm-decreases" } else { "" },
                );
                if proved {
                    decreases_proved = true;
                }
            }
            // Sound auto-inferred termination for non-wrapping stepping `for`-to-`while` loops
            // (`for (let i = init; i < lim; i = (i + K) | 0)` with proved `init >= 0` &
            // `lim <= I32_MAX - (K - 1)`, `LLP 0026.002` §2.4).
            if !decreases_proved
                && from_for_loop
                && dec_exprs.is_empty()
                && let Some(auto_measure) =
                    try_infer_wrapping_step_measure(cond, body, &safe_inv, &loop_mod_locals, self.vmap)
                && prove_while_decreases(
                    &body_in,
                    &body_facts,
                    cond,
                    &auto_measure,
                    body,
                    self.vmap,
                    self.diags,
                    self.fn_summaries,
                )
            {
                decreases_proved = true;
                let (line, col) = self.diags.line_col(span);
                self.push_obligation(
                    "decreases",
                    line,
                    col,
                    ObligationStatus::Proved,
                    "auto-inferred non-wrapping step termination",
                    "dbm-auto-decreases",
                );
            }
            if !decreases_proved {
                *self.unproved_while = true;
            }
            let (line, col) = self.diags.line_col(span);
            self.loop_witnesses.push(LoopWitness {
                file: self.diags.file().to_owned(),
                fn_name: self.fn_name.to_owned(),
                line,
                col,
                invariants: safe_inv.format_invariants(&self.vmap.names),
                checked: inductive,
                decreases_proved,
            });
        }

        let prev_hints = std::mem::take(&mut self.houdini_hints);
        if self.discharge && has_any_checked_indexing_stmts(body) {
            self.houdini_hints = run_template_houdini(&entry, self.vmap, &mut |st| {
                step_once(body, cond, st, &loop_inv_facts, self.vmap, self.diags, self.fn_summaries).normal
            });
        }
        self.facts = loop_inv_facts.clone();
        let mut cond_post = safe_inv.clone();
        self.check_expr(cond, &mut cond_post);
        let body_in = crate::verify_v010::refine_cond_after_havoc(&cond_post, cond, true, self.vmap);
        self.facts.refine_cond(cond, true, &body_in, self.vmap);
        self.kill_pushed_facts(cond);
        let prev_in_loop = self.in_loop;
        let prev_in_block = self.cur_stmt_in_block;
        let prev_loop_brace = self.loop_body_open_brace_end;
        self.in_loop = true;
        self.cur_stmt_in_block = body_open_brace_end.is_some();
        self.loop_body_open_brace_end = body_open_brace_end;
        let body_out = self.exec_stmts(body, body_in);
        self.in_loop = prev_in_loop;
        self.cur_stmt_in_block = prev_in_block;
        self.loop_body_open_brace_end = prev_loop_brace;
        self.facts = loop_inv_facts;
        self.houdini_hints = prev_hints;
        let exit_normal = crate::verify_v010::refine_cond_after_havoc(&cond_post, cond, false, self.vmap)
            .join(&body_out.breaks);
        FlowOut {
            normal: exit_normal,
            breaks: Dbm::bottom(self.vmap.n()),
            break_facts: None,
            continues: Dbm::bottom(self.vmap.n()),
            returns: body_out.returns,
        }
    }
}

fn expr_references_any_local(e: &Expr, set: &BTreeSet<LocalId>) -> bool {
    match &e.kind {
        ExprKind::Local(l) => set.contains(l),
        ExprKind::Bin { left, right, .. }
        | ExprKind::I53Bin { left, right, .. }
        | ExprKind::IntDiv { left, right, .. } => {
            expr_references_any_local(left, set) || expr_references_any_local(right, set)
        }
        ExprKind::Un { arg, .. } | ExprKind::Cast { arg, .. } => expr_references_any_local(arg, set),
        ExprKind::LengthGet { buf } => expr_references_any_local(buf, set),
        _ => false,
    }
}

fn extract_pos_step_add(e: &Expr, iv: LocalId) -> Option<i128> {
    let inner = match &e.kind {
        ExprKind::Bin {
            op: BinOp::BitOr,
            left,
            right,
        } if matches!(right.kind, ExprKind::LitI32(0)) => left.as_ref(),
        ExprKind::Cast {
            to: Ty::I32,
            mode: CastMode::Wrap,
            arg,
        } => arg.as_ref(),
        _ => e,
    };
    let (left, right) = match &inner.kind {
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
        } => (left.as_ref(), right.as_ref()),
        _ => return None,
    };
    let k = match (&left.kind, &right.kind) {
        (ExprKind::Local(l), ExprKind::LitI32(k)) | (ExprKind::LitI32(k), ExprKind::Local(l))
            if *l == iv =>
        {
            *k as i128
        }
        _ => return None,
    };
    (1..=1024).contains(&k).then_some(k)
}

/// Synthesize a candidate `decreases(lim - iv)` ONLY when a `while` loop matches a monotonic
/// `i = (i + K) | 0` (`1 <= K <= 1024`) stepping loop AND DBM proves strict non-wrapping
/// (`iv >= 0` and `lim <= I32_MAX - (K - 1)` for `<`, or `I32_MAX - K` for `<=`, `LLP 0026.002` §2.4).
fn try_infer_wrapping_step_measure(
    cond: &Expr,
    body: &[Stmt],
    safe_inv: &Dbm,
    loop_mod_locals: &BTreeSet<LocalId>,
    vmap: &FnVarMap,
) -> Option<Expr> {
    let ExprKind::Bin {
        op: op @ (BinOp::Lt | BinOp::Le),
        left,
        right,
    } = &cond.kind
    else {
        return None;
    };
    let ExprKind::Local(iv) = left.kind else {
        return None;
    };
    let &iv_v = vmap.local_var.get(&iv)?;
    let lim = eval_lin_expr(right, safe_inv, vmap)?;
    if lim.var == iv_v || expr_references_any_local(right, loop_mod_locals) {
        return None;
    }
    let Some(Stmt::Assign { local, value, .. }) = body.last() else {
        return None;
    };
    if *local != iv {
        return None;
    }
    let step = extract_pos_step_add(value, iv)?;
    // Mandatory non-wrapping gate: `iv >= 0` and `lim_max <= I32_MAX - (step - 1)` (for `<`)
    // or `lim_max <= I32_MAX - step` (for `<=`).
    let iv_min = safe_inv.bounds(iv_v).0?;
    let lim_max = eval_interval(right, safe_inv, vmap)?.1;
    let max_safe_lim = if *op == BinOp::Lt {
        crate::verify_dbm::I32_MAX_128 - (step - 1)
    } else {
        crate::verify_dbm::I32_MAX_128 - step
    };
    if iv_min < 0 || lim_max > max_safe_lim {
        return None;
    }
    Some(Expr::unbranded(
        Ty::I53,
        cond.span,
        ExprKind::I53Bin {
            op: BinOp::Sub,
            left: right.clone(),
            right: left.clone(),
            unchecked: true,
            spec_exact: true,
        },
    ))
}


pub(crate) use crate::verify_t1_vars::{
    apply_parallel_field_updates, apply_union_assign, body_has_opaque_branch,
    collect_local_dbm_vars, forget_local_dbm, has_any_while, join_preserving_union_arms,
};
