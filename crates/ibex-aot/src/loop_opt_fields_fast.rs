//! Zero-frame fast-entry helpers with scalarized non-escaping sentinel records for
//! homogeneous 2-shape property-traversal methods (`loop_opt_fields`).
//!
//! When a 1-parameter method starts with the `bound_entry` pattern (an `!this.<root>`
//! emptiness guard, a non-escaping 2-field `pair` sentinel initialized with `(null, null)`,
//! and a read of `this.<root>`), followed by a 2-link fraction-comparable `FieldLoop` and
//! a straight-line `this.<root> = cur; return;` epilogue, we emit a zero-frame fast-entry
//! helper `{prefix}_fe_{fn_id}` called directly from `CallProp1` sites before pushing a
//! `CallFrame`.
//!
//! The sentinel record is scalarized into two `SmallValue` locals (initially `SV_NULL`,
//! validated against the live constructor prototype on every entry). If a guard fails before
//! any heap write (`!_mutated`), the helper returns `0` and the caller takes its ordinary
//! frame path with zero side effects. If a guard fails after a heap write, the helper records
//! the exact live registers and bail PC into a static bail buffer and returns `2`; the caller
//! then spills its own live registers (GC-safe) and invokes the cold `{prefix}_fe_resume_{fn_id}`
//! helper to lazily allocate the sentinel, apply any pending sentinel writes, materialize
//! `CallFrame`, and resume in `ibex_aot_resume_interpreted`.
//!
//! @ref LLP 0024#23-round-30-2026-12-13 — zero-frame traversal fast-entry with scalarized sentinel

use crate::analyze::{DecodedOp::*, FuncAnalysis, Inst};
use crate::loop_opt_fields::{self, Facts, FieldLoop};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

enum PrefixStep {
    Global { dst: u8, ic: u8 },
    Prop { dst: u8, obj: u8, ic: u8 },
    Null(u8),
    Undef(u8),
    Mov { dst: u8, src: u8 },
    LoadRoot(u8),
}

struct FastTraversal<'a> {
    fn_id: u32,
    fa: &'a FuncAnalysis,
    fl: FieldLoop<'a>,
    tv: u8,
    pred_ic: u8,
    pred_id: u32,
    root_slot_ic: u8,
    root_reg: u8,
    ctor_reg: u8,
    w0: u16,
    w1: u16,
    w0_ic: u8,
    w1_ic: u8,
    prefix_steps: Vec<PrefixStep>,
    dummy_anchor: u8,
    sentinel_regs: BTreeSet<u8>,
    cursor_sentinels: BTreeSet<u8>,
    dead_pair: Option<(u8, u8)>,
    noop_zero_hop: bool,
    space: usize,
}

fn match_traversal<'a>(
    fa: &'a FuncAnalysis,
    method_targets: &BTreeMap<u16, Vec<u32>>,
    analyses: &[Option<FuncAnalysis>],
    compiled_fns: &BTreeSet<u32>,
    pair_space: usize,
) -> Option<FastTraversal<'a>> {
    if fa.meta.flags != 0
        || fa.meta.num_params != 1
        || fa.meta.num_regs > 32
        || fa.label_pcs.len() > 64
        || !fa.handlers.is_empty()
    {
        return None;
    }
    let fl = loop_opt_fields::find(fa)?;
    let root_reg = fl.layout_root()?;
    let inv = fl.inv_inputs();
    if inv != [0] || !fl.can_frac(fa, &inv) || fl.writes.len() != 2 || fl.exit.is_empty() {
        return None;
    }
    let (_, ext_pcs) = fl.collect_targets();
    if !ext_pcs.is_empty() {
        return None;
    }
    let start = fl.body[0].pc;
    let hi = *fa.pc_to_idx.get(&start)?;
    if !(4..=24).contains(&hi) {
        return None;
    }
    let LoadThis(tv) = fa.insts[0].op else { return None };
    let CallProp0 { obj, atom: pred_atom, ic: pred_ic, dst: pred_dst } = fa.insts[1].op else { return None };
    let JFalse { cond, target } = fa.insts[2].op else { return None };
    if obj != tv || pred_dst == tv || cond != pred_dst || target <= fa.insts[2].pc || target >= start {
        return None;
    }
    let (pred_id, root_field, root_slot_ic) = method_targets.get(&pred_atom)?.iter().find_map(|&id| {
        let g = analyses.get(id as usize)?.as_ref()?;
        if !compiled_fns.contains(&id)
            || g.meta.flags != 0
            || g.meta.num_params != 0
            || g.meta.num_regs > 24
            || !g.handlers.is_empty()
            || g.insts.len() != 4
        {
            return None;
        }
        let ops: [_; 4] = std::array::from_fn(|i| g.insts[i].op);
        match ops {
            [LoadThis(t), GetById { obj, atom, ic, dst }, Not { dst: d, src }, Ret(r)]
                if t == obj && dst == src && r == d =>
            {
                Some((id, atom, ic))
            }
            _ => None,
        }
    })?;

    // Check post-exit epilogue: `this.<root_field> = root_reg; return undefined;`
    let exit_last = fl.exit.last()?;
    let exit_end_idx = *fa.pc_to_idx.get(&(exit_last.pc + exit_last.len))?;
    let tail = &fa.insts[exit_end_idx..];
    let _root_put_ok = match tail {
        [Inst { op: PutById { obj, val, atom, .. }, .. }, Inst { op: RetUndef, pc: p1, .. }]
            if *obj == tv && *val == root_reg && *atom == root_field && !fa.label_pcs.contains(p1) =>
        {
            true
        }
        [
            Inst { op: PutById { obj, val, atom, .. }, .. },
            Inst { op: LoadUndef(u), pc: p1, .. },
            Inst { op: Ret(r), pc: p2, .. },
        ] if *obj == tv
            && *val == root_reg
            && *atom == root_field
            && u == r
            && !fa.label_pcs.contains(p1)
            && !fa.label_pcs.contains(p2) =>
        {
            true
        }
        _ => return None,
    };
    let _ = _root_put_ok;

    // Match straight-line prefix `target..hi`: ctor lookup + single `Construct(null, null)` + root load.
    let target_idx = *fa.pc_to_idx.get(&target)?;
    let mut prefix_steps = Vec::new();
    let mut null_regs = BTreeSet::new();
    let mut sentinel_regs = BTreeSet::new();
    let mut ctor_reg = None;
    let mut root_loaded = false;
    for inst in &fa.insts[target_idx..hi] {
        let d = match inst.op {
            GetGlobalById { dst, ic, .. } if ctor_reg.is_none() => {
                null_regs.remove(&dst);
                prefix_steps.push(PrefixStep::Global { dst, ic });
                dst
            }
            GetById { obj, atom, dst, .. } if obj == tv && atom == root_field => {
                null_regs.remove(&dst);
                if dst == root_reg {
                    root_loaded = true;
                }
                prefix_steps.push(PrefixStep::LoadRoot(dst));
                dst
            }
            GetById { dst, obj, ic, .. } if ctor_reg.is_none() => {
                null_regs.remove(&dst);
                prefix_steps.push(PrefixStep::Prop { dst, obj, ic });
                dst
            }
            LoadNull(dst) => {
                null_regs.insert(dst);
                prefix_steps.push(PrefixStep::Null(dst));
                dst
            }
            LoadUndef(dst) => {
                null_regs.remove(&dst);
                prefix_steps.push(PrefixStep::Undef(dst));
                dst
            }
            Mov { dst, src } => {
                if sentinel_regs.contains(&src) {
                    sentinel_regs.insert(dst);
                } else {
                    sentinel_regs.remove(&dst);
                }
                if null_regs.contains(&src) {
                    null_regs.insert(dst);
                } else {
                    null_regs.remove(&dst);
                }
                if dst == root_reg && !sentinel_regs.contains(&dst) {
                    root_loaded = true;
                }
                prefix_steps.push(PrefixStep::Mov { dst, src });
                dst
            }
            Construct { dst, base, argc: 2 } if ctor_reg.is_none() => {
                if !null_regs.contains(&(base + 2)) || !null_regs.contains(&(base + 3)) {
                    return None;
                }
                ctor_reg = Some(base);
                sentinel_regs.insert(dst);
                null_regs.remove(&dst);
                dst
            }
            _ => return None,
        };
        if d == tv || d == 0 {
            return None;
        }
    }
    let ctor_reg = ctor_reg?;
    sentinel_regs.retain(|&r| fa.live_in[hi].contains(r));
    if !root_loaded || sentinel_regs.len() < 2 || sentinel_regs.contains(&root_reg) {
        return None;
    }

    // Verify non-escaping sentinel invariant across `fl.body` and `fl.exit`.
    let mut written_sentinels = BTreeSet::new();
    let mut read_in_body = BTreeSet::new();
    let mut read_in_exit = BTreeSet::new();
    for (in_exit, inst) in fl
        .body
        .iter()
        .map(|i| (false, i))
        .chain(fl.exit.iter().map(|i| (true, i)))
    {
        match inst.op {
            GetById { obj, dst, atom, .. } => {
                if sentinel_regs.contains(&dst) {
                    return None;
                }
                if sentinel_regs.contains(&obj) {
                    if !in_exit || !fl.writes.contains(&atom) {
                        return None;
                    }
                    read_in_exit.insert(obj);
                }
            }
            PutById { obj, val, atom, .. } => {
                if sentinel_regs.contains(&val) {
                    return None;
                }
                if sentinel_regs.contains(&obj) && !fl.writes.contains(&atom) {
                    return None;
                }
            }
            Mov { dst, src } => {
                if sentinel_regs.contains(&src) {
                    return None;
                }
                if sentinel_regs.contains(&dst) {
                    if in_exit {
                        return None;
                    }
                    written_sentinels.insert(dst);
                }
            }
            JTrue { cond, .. } | JFalse { cond, .. } if sentinel_regs.contains(&cond) => {
                read_in_body.insert(cond);
            }
            JLess { a, b, .. } | Lt { a, b, .. } | Gt { a, b, .. } => {
                if sentinel_regs.contains(&a) || sentinel_regs.contains(&b) {
                    return None;
                }
                if let Lt { dst, .. } | Gt { dst, .. } = inst.op
                    && sentinel_regs.contains(&dst)
                {
                    return None;
                }
            }
            _ => {}
        }
    }
    if !read_in_body.is_empty() || read_in_exit.len() != 1 {
        return None;
    }
    let dummy_anchor = *read_in_exit.iter().next()?;
    if written_sentinels.contains(&dummy_anchor) {
        return None;
    }
    let cursor_sentinels: BTreeSet<u8> = sentinel_regs
        .iter()
        .copied()
        .filter(|&r| r != dummy_anchor)
        .collect();
    if cursor_sentinels.is_empty() || cursor_sentinels.iter().any(|r| !written_sentinels.contains(r)) {
        return None;
    }
    let mut w_iter = fl.writes.iter().copied();
    let w0 = w_iter.next()?;
    let w1 = w_iter.next()?;
    let w0_ic = fl.slots[&w0];
    let w1_ic = fl.slots[&w1];

    // Check if exit only re-links root_reg and sentinels so 0-hop break (`!_mutated && cursors == 0`) is a no-op.
    let noop_zero_hop = fl.exit.iter().all(|inst| match inst.op {
        GetById { obj, atom, .. } => (obj == root_reg || obj == dummy_anchor) && fl.writes.contains(&atom),
        PutById { obj, atom, .. } => (obj == root_reg || cursor_sentinels.contains(&obj)) && fl.writes.contains(&atom),
        _ => false,
    });
    let mut live_any: BTreeSet<u8> = fl.used_regs().into_iter().collect();
    live_any.insert(0);
    live_any.insert(tv);
    live_any.insert(dummy_anchor);
    live_any.insert(root_reg);
    live_any.extend(&cursor_sentinels);
    let mut dead_it = (0..fa.meta.num_regs as u8).filter(|r| !live_any.contains(r));
    let dead_pair = dead_it.next().and_then(|d0| dead_it.next().map(|d1| (d0, d1)));

    Some(FastTraversal {
        fn_id: fa.fn_id,
        fa,
        fl,
        tv,
        pred_ic,
        pred_id,
        root_slot_ic,
        root_reg,
        ctor_reg,
        w0,
        w1,
        w0_ic,
        w1_ic,
        prefix_steps,
        dummy_anchor,
        sentinel_regs,
        cursor_sentinels,
        dead_pair,
        noop_zero_hop,
        space: usize::from(fa.meta.num_regs).max(pair_space).max(24),
    })
}

/// Emit zero-frame fast-entry helpers for all eligible traversal methods in the module.
/// Returns `(fn_id -> required register stack headroom, fn_ids with typed-tier entry)`.
pub(crate) fn helpers(
    out: &mut String,
    method_targets: &BTreeMap<u16, Vec<u32>>,
    analyses: &[Option<FuncAnalysis>],
    compiled_fns: &BTreeSet<u32>,
    has_pair: bool,
    prefix: &str,
) -> (BTreeMap<u32, usize>, BTreeSet<u32>) {
    let mut out_map = BTreeMap::new();
    let mut ty_ids = BTreeSet::new();
    if !has_pair {
        return (out_map, ty_ids);
    }
    let pair_ctors: Vec<u32> = analyses
        .iter()
        .flatten()
        .filter(|g| crate::capture_group::pair(g))
        .map(|g| g.fn_id)
        .collect();
    if pair_ctors.is_empty() {
        return (out_map, ty_ids);
    }
    let pair_space = analyses
        .iter()
        .flatten()
        .filter(|g| crate::capture_group::pair(g))
        .map(|g| usize::from(g.meta.num_regs))
        .max()
        .unwrap_or(24)
        .max(24);
    for fa in analyses.iter().flatten() {
        if let Some(ft) = match_traversal(fa, method_targets, analyses, compiled_fns, pair_space) {
            if emit_one(out, &ft, &pair_ctors, prefix) {
                ty_ids.insert(ft.fn_id);
            }
            out_map.insert(ft.fn_id, ft.space);
        }
    }
    (out_map, ty_ids)
}

fn emit_one(out: &mut String, ft: &FastTraversal<'_>, pair_ctors: &[u32], prefix: &str) -> bool {
    let id = ft.fn_id;
    let nregs = usize::from(ft.fa.meta.num_regs);
    let start = ft.fl.body[0].pc;
    let (w0, w1) = (ft.w0, ft.w1);
    let (miss_pcs, _) = ft.fl.collect_targets();
    let used = ft.fl.used_regs();

    // 1. Cold bail state + lazy dummy/CallFrame materialization helper.
    let mut active_regs: BTreeSet<u8> = used.iter().copied().collect();
    active_regs.remove(&0);
    active_regs.remove(&ft.dummy_anchor);
    active_regs.insert(ft.root_reg);
    active_regs.extend(&ft.cursor_sentinels);

    let mut unpack_loop = String::new();
    for &r in &active_regs {
        if ft.cursor_sentinels.contains(&r) {
            let _ = writeln!(
                unpack_loop,
                "    _nr[{r}] = (st->sv_regs[{r}] == 0u) ? _dummy : ((st->sv_regs[{r}] == SV_NULL) ? ETAG_NULL : (PTAG_OBJECT | st->sv_regs[{r}]));"
            );
        } else {
            let _ = writeln!(unpack_loop, "    _nr[{r}] = unpack_sv(vm->cage_base, st->sv_regs[{r}]);");
        }
    }
    let _ = writeln!(
        out,
        "typedef struct {{
    uint32_t miss_pc, budget;
    uint32_t d_val[2];
    uint64_t a0;
    uint32_t sv_regs[{nregs}];
}} {prefix}_fe_bail_{id};
static {prefix}_fe_bail_{id} {prefix}_fe_st_{id};
static __attribute__((cold, noinline, unused)) int32_t {prefix}_fe_resume_{id}(
    VmState *vm, CallFrame *fp, uint64_t cv, uint64_t tv,
    const uint8_t *ret_ip, uint8_t dst_reg, uint8_t call_len, uint64_t *out_ret) {{
    {prefix}_fe_bail_{id} *st = &{prefix}_fe_st_{id};
    FuncExecMeta *cfm = &vm->funcs[{id}u];
    const Pic4 *ics = cfm->ics;
    uint8_t *cage = vm->cage_base;
    vm->fuel_budget_left = st->budget;"
    );
    let mut r_pref = BTreeSet::new();
    for step in &ft.prefix_steps {
        match *step {
            PrefixStep::Global { dst, .. } => { r_pref.insert(dst); }
            PrefixStep::Prop { dst, obj, .. } => { r_pref.insert(dst); r_pref.insert(obj); }
            _ => {}
        }
    }
    r_pref.insert(ft.ctor_reg);
    for &r in &r_pref {
        let _ = writeln!(out, "    uint64_t v_{r} = ETAG_UNDEFINED;");
    }
    for step in &ft.prefix_steps {
        match *step {
            PrefixStep::Global { dst, ic } => {
                let _ = writeln!(out, "    (void)inline_pic_get_own_props(cage, vm->global_obj, &ics[{ic}u], &v_{dst});");
            }
            PrefixStep::Prop { dst, obj, ic } => {
                let _ = writeln!(
                    out,
                    "    {{ uint32_t _p = (uint32_t)v_{obj}; if (cage[_p] == CELL_CLOSURE) _p = rd_u32(cage + _p + 16u); (void)inline_pic_get_own_props(cage, _p, &ics[{ic}u], &v_{dst}); }}"
                );
            }
            _ => {}
        }
    }
    let cr_res = ft.ctor_reg;
    let _ = writeln!(
        out,
        "    uint64_t _dummy = ETAG_UNDEFINED;
    if (!{prefix}_pair(vm, vm->cage_base, v_{cr_res}, ETAG_NULL, ETAG_NULL, &_dummy)) {{
        uint64_t _ca[2] = {{ ETAG_NULL, ETAG_NULL }};
        vm->fp = fp;
        _dummy = ibex_slow_construct(vm, v_{cr_res}, _ca, 2u);
        if (vm->status != DISPATCH_OK) return vm->status;
    }}
    if (st->d_val[0] != SV_EMPTY) {{
        uint64_t _v = st->d_val[0] == SV_NULL ? ETAG_NULL : (PTAG_OBJECT | st->d_val[0]);
        vm->fp = fp;
        (void)ibex_slow_put_by_id(vm, _dummy, _v, {w0}u, &cfm->ics[{w0_ic}u]);
        if (vm->status != DISPATCH_OK) return vm->status;
    }}
    if (st->d_val[1] != SV_EMPTY) {{
        uint64_t _v = st->d_val[1] == SV_NULL ? ETAG_NULL : (PTAG_OBJECT | st->d_val[1]);
        vm->fp = fp;
        (void)ibex_slow_put_by_id(vm, _dummy, _v, {w1}u, &cfm->ics[{w1_ic}u]);
        if (vm->status != DISPATCH_OK) return vm->status;
    }}
    CallFrame *_nxt = fp + 1;
    uint64_t *_nr = fp->regs + fp->num_regs;
    for (uint32_t _i = 0u; _i < {nregs}u; _i++) _nr[_i] = ETAG_UNDEFINED;
    _nr[0] = st->a0;
    _nr[{da}] = _dummy;
    _nr[{tv}] = tv;
{unpack_loop}    _nxt->saved_ip = ret_ip;
    _nxt->saved_regs = fp->regs;
    _nxt->saved_ics = vm->funcs[fp->fn_id].ics;
    _nxt->regs = _nr;
    _nxt->closure = cv;
    _nxt->this_val = tv;
    uint64_t _fmeta = (uint64_t){id}u | ((uint64_t){nregs}u << 32) | ((uint64_t)dst_reg << 48) | ((uint64_t)call_len << 56);
    memcpy(&_nxt->fn_id, &_fmeta, 8);
    _nxt->argc = 1u;
    _nxt->mod_id = vm->cur_module_id;
    vm->fp = _nxt;
    vm->cur_ip = cfm->code + st->miss_pc;
    return ibex_aot_resume_interpreted(vm, _nxt, out_ret);
}}",
        w0_ic = ft.w0_ic,
        w1_ic = ft.w1_ic,
        da = ft.dummy_anchor,
        tv = ft.tv,
    );

    // 2. Cold constructor + prototype-default validator (populates GC-safe shape/slot cache).
    let mut pair_cases = String::new();
    for &cid in pair_ctors {
        let _ = writeln!(
            pair_cases,
            "        case {cid}u: _pm = (vm->funcs[{cid}u].aot_fn == {prefix}_fn_{cid}); break;"
        );
    }
    // Check if prefix resolves ctor via `Global -> optional Prop` (1 or 2 steps) for ultra-lean inline fast-check!
    let mut g_ic_opt = None;
    let mut p_ic_opt = None;
    let mut fast_ctor_chain = true;
    let mut cur_r = None;
    for step in &ft.prefix_steps {
        match *step {
            PrefixStep::Global { dst, ic } if g_ic_opt.is_none() => {
                g_ic_opt = Some(ic);
                cur_r = Some(dst);
            }
            PrefixStep::Prop { dst, obj, ic } if cur_r == Some(obj) && p_ic_opt.is_none() => {
                p_ic_opt = Some(ic);
                cur_r = Some(dst);
            }
            PrefixStep::Global { .. } | PrefixStep::Prop { .. } => {
                fast_ctor_chain = false;
            }
            _ => {}
        }
    }
    if cur_r != Some(ft.ctor_reg) || g_ic_opt.is_none() {
        fast_ctor_chain = false;
    }

    let _ = writeln!(
        out,
        "typedef struct {{
    const VmState *vm;
    const uint8_t *cage;
    uint32_t ep, mod, gobj, ok, nw;
    uint32_t wa[16], wv[16];
    uint32_t sh0, sh1, maxslot;
    uint32_t pv0, pv1, root_sh, root_sl;
    uint32_t slots[16];
}} {prefix}_fe_cache_{id};
static {prefix}_fe_cache_{id} {prefix}_fe_c_{id};
static __attribute__((cold, noinline, unused)) int {prefix}_fe_ctor_slow_{id}(
    VmState *vm, const uint8_t *cage, const Pic4 *ics) {{
    {prefix}_fe_c_{id}.ok = 0u;"
    );
    let mut pref_regs = BTreeSet::new();
    for step in &ft.prefix_steps {
        match *step {
            PrefixStep::Global { dst, .. } | PrefixStep::Null(dst) | PrefixStep::Undef(dst) | PrefixStep::LoadRoot(dst) => {
                pref_regs.insert(dst);
            }
            PrefixStep::Prop { dst, obj, .. } => {
                pref_regs.insert(dst);
                pref_regs.insert(obj);
            }
            PrefixStep::Mov { dst, src } => {
                pref_regs.insert(dst);
                pref_regs.insert(src);
            }
        }
    }
    pref_regs.insert(ft.ctor_reg);
    for &r in &pref_regs {
        if !ft.sentinel_regs.contains(&r) {
            let _ = writeln!(out, "    uint64_t v_{r} = ETAG_UNDEFINED;");
        }
    }
    let mut prop_obj_var = String::new();
    let mut prop_src_var = String::new();
    for step in &ft.prefix_steps {
        match *step {
            PrefixStep::Global { dst, ic } => {
                let _ = writeln!(
                    out,
                    "    if (!inline_pic_get_own_props(cage, vm->global_obj, &ics[{ic}u], &v_{dst})) return 0;"
                );
            }
            PrefixStep::Prop { dst, obj, ic } => {
                prop_obj_var = format!("_p_{dst}");
                prop_src_var = format!("v_{obj}");
                let _ = writeln!(
                    out,
                    "    uint32_t _p_{dst} = 0u;
    {{ if ((v_{obj} & PTAG_MASK) != PTAG_OBJECT) return 0;
        uint32_t _p = (uint32_t)v_{obj};
        if (cage[_p] == CELL_CLOSURE) _p = rd_u32(cage + _p + 16u);
        if (!_p || cage[_p] != CELL_OBJECT || !inline_pic_get_own_props(cage, _p, &ics[{ic}u], &v_{dst})) return 0;
        _p_{dst} = _p; }}"
                );
            }
            PrefixStep::Null(dst) if !ft.sentinel_regs.contains(&dst) => {
                let _ = writeln!(out, "    v_{dst} = ETAG_NULL;");
            }
            PrefixStep::Undef(dst) if !ft.sentinel_regs.contains(&dst) => {
                let _ = writeln!(out, "    v_{dst} = ETAG_UNDEFINED;");
            }
            PrefixStep::Mov { dst, src } if !ft.sentinel_regs.contains(&dst) && !ft.sentinel_regs.contains(&src) => {
                let _ = writeln!(out, "    v_{dst} = v_{src};");
            }
            _ => {}
        }
    }
    let cr = ft.ctor_reg;
    let _ = writeln!(
        out,
        "    if ((v_{cr} & PTAG_MASK) != PTAG_OBJECT) return 0;
    uint32_t _ctor = (uint32_t)v_{cr};
    const uint8_t *_ccl = cage + _ctor;
    uint64_t _ccw0; memcpy(&_ccw0, _ccl, 8);
    if ((uint8_t)_ccw0 != CELL_CLOSURE) return 0;
    uint32_t _cid = (uint32_t)(_ccw0 >> 32), _cish = rd_u32(_ccl + 12u), _ccpr = rd_u32(_ccl + 16u), _cmod = rd_u32(_ccl + 20u);
    if (!_cish || !_ccpr || _cmod != vm->cur_module_id) return 0;
    int _pm = 0;
    switch (_cid) {{
{pair_cases}        default: break;
    }}
    const Pic4 *_cpic = vm->funcs[_cid].ics;
    if (!_pm || !_cpic) return 0;
    {{
        const PicEntry *_pa = _cpic[0].entries, *_pb = _cpic[1].entries;
        uint32_t _ep = (vm->proto_epoch << 8) | PIC_ADD_INLINE;
        if (_pa->shape_id != _cish || _pa->kind_epoch != _ep || _pa->slot != 0u || !_pa->aux_u32 ||
            _pb->shape_id != _pa->aux_u32 || _pb->kind_epoch != _ep || _pb->slot != 1u || !_pb->aux_u32) return 0;
    }}
    uint32_t _pv = inline_ctor_proto(vm, cage, _ccpr);
    if (!_pv || cage[_pv] != CELL_OBJECT) return 0;
    uint64_t _pvh; memcpy(&_pvh, cage + _pv, 8);
    uint32_t _pvcap = ((uint32_t)_pvh) >> 16;
    uint32_t _s0 = ibex_aot_own_slot(vm, _pv, {w0}u), _s1 = ibex_aot_own_slot(vm, _pv, {w1}u);
    if (_s0 >= _pvcap || _s1 >= _pvcap ||
        rd_u32(cage + _pv + OFF_OBJ_SLOTS + _s0 * 4u) != SV_NULL ||
        rd_u32(cage + _pv + OFF_OBJ_SLOTS + _s1 * 4u) != SV_NULL) return 0;"
    );
    if fast_ctor_chain {
        let g_ic = g_ic_opt.unwrap();
        let _ = writeln!(
            out,
            "    /* Record tenured witness addresses (same non-moving old-gen invariant as ty_enter). */
    uint32_t _wa[16], _wv[16], _nw = 0u, _ns = vm->nursery_start, _nsz = vm->nursery_size;
    int _tenured = (vm->global_obj - _ns >= _nsz);
    #define FE_W(addr, val) do {{ uint32_t _a = (addr); if (!_a || _a - _ns < _nsz || _nw >= 16u) _tenured = 0; else {{ _wa[_nw] = _a; _wv[_nw] = (val); _nw++; }} }} while (0)
    #define FE_PIC_SLOT(obj, pic, out_a) do {{ \\
        uint32_t _o = (obj), _sh = rd_u32(cage + _o + 4u), _cap = rd_u32(cage + _o) >> 16, _ov = rd_u32(cage + _o + OFF_OBJ_OVERFLOW), _sl = UINT32_MAX; \\
        (out_a) = 0u; \\
        for (int _k = 0; _k < 4; _k++) {{ \\
            if ((pic)->entries[_k].shape_id == _sh) {{ \\
                uint32_t _kd = (pic)->entries[_k].kind_epoch & 0xffu; \\
                if (_kd == PIC_OWN_INLINE) _sl = (pic)->entries[_k].slot; \\
                else if (_kd == PIC_OWN_OVERFLOW) _sl = (pic)->entries[_k].aux_u32 + (pic)->entries[_k].slot; \\
                break; \\
            }} \\
        }} \\
        if (_sl < _cap) (out_a) = _o + OFF_OBJ_SLOTS + _sl * 4u; \\
        else if (_sl != UINT32_MAX && _ov && _sl - _cap < rd_u32(cage + _ov + OFF_SVA_LEN)) (out_a) = _ov + OFF_SVA_SLOTS + (_sl - _cap) * 4u; \\
    }} while (0)
    {{
        uint32_t _g = vm->global_obj, _ga = 0u;
        FE_PIC_SLOT(_g, &ics[{g_ic}u], _ga);
        FE_W(_g + 4u, rd_u32(cage + _g + 4u));
        FE_W(_g + OFF_OBJ_OVERFLOW, rd_u32(cage + _g + OFF_OBJ_OVERFLOW));
        FE_W(_ga, _ga ? rd_u32(cage + _ga) : 0u);
    }}"
        );
        if let Some(p_ic) = p_ic_opt {
            let _ = writeln!(
                out,
                "    {{
        uint32_t _src = (uint32_t){prop_src_var}, _po = {prop_obj_var}, _pa = 0u;
        if (cage[_src] == CELL_CLOSURE) FE_W(_src + 16u, _po);
        FE_PIC_SLOT(_po, &ics[{p_ic}u], _pa);
        FE_W(_po + 4u, rd_u32(cage + _po + 4u));
        FE_W(_po + OFF_OBJ_OVERFLOW, rd_u32(cage + _po + OFF_OBJ_OVERFLOW));
        FE_W(_pa, _pa ? rd_u32(cage + _pa) : 0u);
    }}"
            );
        }
        let _ = writeln!(
            out,
            "    {{
        uint32_t _cpr_cap = rd_u32(cage + _ccpr) >> 16, _cpr_ov = rd_u32(cage + _ccpr + OFF_OBJ_OVERFLOW), _pva = 0u;
        for (uint32_t _j = 0u; _j < _cpr_cap; _j++) {{
            if (rd_u32(cage + _ccpr + OFF_OBJ_SLOTS + _j * 4u) == _pv) {{ _pva = _ccpr + OFF_OBJ_SLOTS + _j * 4u; break; }}
        }}
        if (!_pva && _cpr_ov) {{
            uint32_t _olen = rd_u32(cage + _cpr_ov + OFF_SVA_LEN);
            for (uint32_t _j = 0u; _j < _olen; _j++) {{
                if (rd_u32(cage + _cpr_ov + OFF_SVA_SLOTS + _j * 4u) == _pv) {{ _pva = _cpr_ov + OFF_SVA_SLOTS + _j * 4u; break; }}
            }}
        }}
        FE_W(_ctor + 12u, _cish);
        FE_W(_ctor + 16u, _ccpr);
        FE_W(_ccpr + 4u, rd_u32(cage + _ccpr + 4u));
        FE_W(_ccpr + OFF_OBJ_OVERFLOW, _cpr_ov);
        FE_W(_pva, _pv);
        FE_W(_pv + OFF_OBJ_SLOTS + _s0 * 4u, SV_NULL);
        FE_W(_pv + OFF_OBJ_SLOTS + _s1 * 4u, SV_NULL);
    }}
    #undef FE_PIC_SLOT
    #undef FE_W
    if (_tenured) {{
        {prefix}_fe_cache_{id} *_c = &{prefix}_fe_c_{id};
        _c->vm = vm; _c->cage = cage; _c->ep = vm->proto_epoch; _c->mod = vm->cur_module_id;
        _c->gobj = vm->global_obj; _c->nw = _nw;
        _c->pv0 = _pv + OFF_OBJ_SLOTS + _s0 * 4u; _c->pv1 = _pv + OFF_OBJ_SLOTS + _s1 * 4u;
        _c->root_sh = 0u; _c->root_sl = 0u;
        for (uint32_t _i = 0u; _i < _nw; _i++) {{ _c->wa[_i] = _wa[_i]; _c->wv[_i] = _wv[_i]; }}
        _c->ok = 1u;
    }}"
        );
    }
    out.push_str("    return 1;\n}\n");

    // 3. Cold slot-cache populator for `(sh0, sh1)` (shape layouts are immutable!).
    let slot_atoms: Vec<u16> = ft.fl.slots.keys().copied().collect();
    let _ = writeln!(
        out,
        "static __attribute__((cold, noinline, unused)) int {prefix}_fe_slots_slow_{id}(
    const Pic4 *ics, uint32_t sh0, uint32_t sh1) {{"
    );
    for (idx, &atom) in slot_atoms.iter().enumerate() {
        let ic = ft.fl.slots[&atom];
        let _ = writeln!(
            out,
            "    uint32_t s{idx}a = aot_loop_slot(&ics[{ic}u], sh0), s{idx}b = aot_loop_slot(&ics[{ic}u], sh1);"
        );
    }
    let mut checks = Vec::new();
    for (idx, &atom) in slot_atoms.iter().enumerate() {
        if !ft.fl.writes.contains(&atom) {
            checks.push(format!("s{idx}a != s{idx}b"));
        }
        checks.push(format!("s{idx}a == UINT32_MAX"));
        checks.push(format!("s{idx}b == UINT32_MAX"));
    }
    let _ = writeln!(out, "    if ({}) return 0;", checks.join(" || "));
    let _ = writeln!(out, "    {prefix}_fe_cache_{id} *_c = &{prefix}_fe_c_{id};\n    uint32_t _mx = 0u;");
    for idx in 0..slot_atoms.len() {
        let _ = writeln!(
            out,
            "    if (s{idx}a > _mx) _mx = s{idx}a; if (s{idx}b > _mx) _mx = s{idx}b;
    _c->slots[{}] = s{idx}a; _c->slots[{}] = s{idx}b;",
            idx * 2,
            idx * 2 + 1
        );
    }
    out.push_str("    _c->maxslot = _mx; _c->sh0 = sh0; _c->sh1 = sh1;\n    return 1;\n}\n");

    // 4. Lean hot fast-entry helper!
    let _ = writeln!(
        out,
        "static __attribute__((noinline, unused)) int {prefix}_fe_{id}(
    VmState * __restrict vm, uint8_t * __restrict cage, uint64_t tv, uint64_t a0, uint32_t *budget_io) {{
    uint32_t budget = *budget_io;
    if (__builtin_expect((tv & PTAG_MASK) != PTAG_OBJECT || budget <= 4u || vm->gc_stress ||
        vm->fuel_remaining_u64 != UINT64_MAX, 0)) return 0;
    const FuncExecMeta *fm = &vm->funcs[{id}u];
    const Pic4 *ics = fm->ics;
    if (__builtin_expect(!ics || !vm->funcs[{pred_id}u].ics || vm->funcs[{pred_id}u].aot_fn != {prefix}_fn_{pred_id}, 0)) return 0;
    uint32_t method;
    if (__builtin_expect(!aot_proto_method(vm, cage, (uint32_t)tv, &ics[{pred_ic}u], &method) ||
        cage[method] != CELL_CLOSURE || rd_u32(cage + method + 4u) != {pred_id}u ||
        rd_u32(cage + method + 20u) != vm->cur_module_id, 0)) return 0;
    uint8_t *to = cage + (uint32_t)tv;
    uint64_t th; memcpy(&th, to, 8);
    uint32_t tsh = (uint32_t)(th >> 32), tic = ((uint32_t)th) >> 16;
    const PicEntry *rpe = &vm->funcs[{pred_id}u].ics[{root_slot_ic}u].entries[0];
    if (rpe->shape_id != tsh) {{
        if (rpe[1].shape_id == tsh) rpe = &rpe[1];
        else return 0;
    }}
    if (__builtin_expect(!tsh || (rpe->kind_epoch & 0xffu) != PIC_OWN_INLINE || rpe->slot >= tic, 0)) return 0;
    uint32_t root_slot = rpe->slot;
    uint32_t rsv; memcpy(&rsv, to + OFF_OBJ_SLOTS + root_slot * 4u, 4);
    if (__builtin_expect((rsv & STAG_MASK) != STAG_OBJECT || rsv == 0u, 0)) return 0;
    const {prefix}_fe_cache_{id} *_fc = &{prefix}_fe_c_{id};",
        pred_id = ft.pred_id,
        pred_ic = ft.pred_ic,
        root_slot_ic = ft.root_slot_ic,
    );
    if fast_ctor_chain {
        let _ = writeln!(
            out,
            "    {{
        int _cok = (_fc->ok && _fc->vm == vm && _fc->cage == cage &&
            vm->proto_epoch == _fc->ep && vm->global_obj == _fc->gobj && vm->cur_module_id == _fc->mod);
        if (__builtin_expect(_cok, 1)) {{
            uint32_t _nw = _fc->nw;
            for (uint32_t _i = 0u; _i < _nw; _i++) {{
                if (__builtin_expect(rd_u32(cage + _fc->wa[_i]) != _fc->wv[_i], 0)) {{ _cok = 0; break; }}
            }}
        }}
        if (__builtin_expect(!_cok, 0)) {{ if (!{prefix}_fe_ctor_slow_{id}(vm, cage, ics)) return 0; }}
    }}"
        );
    } else {
        let _ = writeln!(out, "    if (!{prefix}_fe_ctor_slow_{id}(vm, cage, ics)) return 0;");
    }

    // Validate invariant fraction key + cached homogeneous 2-shape layout.
    let seed = ft.fl.seed;
    let _ = writeln!(
        out,
        "    if (__builtin_expect(a0 >= FIRST_TAG_BITS, 0)) return 0;
    double field_input_0 = u64_to_f64(a0);
    uint32_t field_frac_0 = 0u;
    if ((a0 & 0x1ffffffu) == 0u && a0 < UINT64_C(0x3ff0000000000000)) {{
        double _sc = field_input_0 * 0x1p28;
        uint32_t _fn = (uint32_t)_sc;
        if (_fn && (double)_fn == _sc) field_frac_0 = (_fn << 3) | 0x80000007u;
    }}
    if (__builtin_expect(!field_frac_0, 0)) return 0;
    uint32_t sh0 = ics[{seed}u].entries[0].shape_id, sh1 = ics[{seed}u].entries[1].shape_id;
    if (__builtin_expect(!sh0, 0)) return 0;
    if (!sh1) sh1 = sh0;
    if (__builtin_expect(sh0 != _fc->sh0 || sh1 != _fc->sh1, 0)) {{
        if (!{prefix}_fe_slots_slow_{id}(ics, sh0, sh1)) return 0;
    }}"
    );
    for (idx, &atom) in slot_atoms.iter().enumerate() {
        let _ = writeln!(
            out,
            "    uint32_t s{atom}a = _fc->slots[{}], s{atom}b = _fc->slots[{}];",
            idx * 2,
            idx * 2 + 1
        );
    }
    let _ = writeln!(
        out,
        "    uint32_t maxslot = _fc->maxslot;
    uint32_t _cap = rd_u32(cage + rsv) >> 16;
    if (__builtin_expect(maxslot >= _cap, 0)) return 0;
    uint64_t field_mask = ~(uint64_t)FLAG_REMEMBERED, field_delta = (uint64_t)(sh0 ^ sh1) << 32;
    uint64_t field_expected = ((uint64_t)sh0 << 32) | (_cap << 16) | CELL_OBJECT;
    uint32_t field_young = vm->nursery_start, field_span = vm->nursery_size;
    uint32_t _d_{w0} = SV_EMPTY, _d_{w1} = SV_EMPTY;
    int _mutated = 0;
    uint32_t _bail_pc = {start}u;
    budget -= 2u;"
    );

    for &r in &active_regs {
        let init = if r == ft.root_reg {
            "rsv"
        } else if ft.cursor_sentinels.contains(&r) {
            "0u"
        } else {
            "SV_UNDEFINED"
        };
        let _ = writeln!(out, "    uint32_t r{r} = {init};");
    }

    // Emit generic frac loop body + scalarized-sentinel exit!
    emit_fast_body(out, ft);
    emit_fast_exit(out, ft);

    // Final `this.<root_field> = current` store (direct to `to` + write barrier, zero PIC overhead!).
    let rr = ft.root_reg;
    let _ = writeln!(
        out,
        "    memcpy(to + OFF_OBJ_SLOTS + root_slot * 4u, &r{rr}, 4);
    if (__builtin_expect(((r{rr} - field_young) < field_span) & (((uint32_t)tv - field_young) >= field_span), 0)) {{
        if (r{rr} != SV_NULL && !(rd_u32(to) & FLAG_REMEMBERED)) ibex_slow_write_barrier(vm, (uint32_t)tv);
    }}
    *budget_io = budget;
    return 1;"
    );

    // Cold bail labels -> pre-mutation returns 0 (zero side effects!), post-mutation stores raw 32-bit sv_regs & returns 2!
    for &pc in &miss_pcs {
        let _ = writeln!(out, "fe_miss_{pc}: _bail_pc = {pc}u; goto fe_bail;");
    }
    let _ = writeln!(
        out,
        "fe_bail:
    if (!_mutated) return 0;
    {prefix}_fe_bail_{id} *_st = &{prefix}_fe_st_{id};
    _st->miss_pc = _bail_pc;
    _st->budget = budget;
    _st->a0 = a0;
    _st->d_val[0] = _d_{w0}; _st->d_val[1] = _d_{w1};"
    );
    for &r in &active_regs {
        let _ = writeln!(out, "    _st->sv_regs[{r}] = r{r};");
    }
    out.push_str("    return 2;\n}\n");

    // 5. Typed-tier raw-SmallValue entry + GC-safe frame materializer (skips aot_proto_method,
    //    14-witness loop, and double->fraction conversion since ty_fast already certified classes).
    let Some((d0, d1)) = ft.dead_pair.filter(|_| fast_ctor_chain) else {
        return false;
    };
    let mut pre_unpack = String::new();
    let mut patch_sentinels = String::new();
    for &r in &active_regs {
        if ft.cursor_sentinels.contains(&r) {
            let _ = writeln!(
                pre_unpack,
                "    if (st->sv_regs[{r}] != 0u) _nr[{r}] = (st->sv_regs[{r}] == SV_NULL) ? ETAG_NULL : (PTAG_OBJECT | st->sv_regs[{r}]);"
            );
            let _ = writeln!(
                patch_sentinels,
                "    if (st->sv_regs[{r}] == 0u) _nr[{r}] = _nr[{da}];",
                da = ft.dummy_anchor
            );
        } else {
            let _ = writeln!(pre_unpack, "    _nr[{r}] = unpack_sv(cage, st->sv_regs[{r}]);");
        }
    }
    let mut ctor_lookup_mat = String::new();
    for &r in &r_pref {
        let _ = writeln!(ctor_lookup_mat, "    uint64_t v_{r} = ETAG_UNDEFINED;");
    }
    for step in &ft.prefix_steps {
        match *step {
            PrefixStep::Global { dst, ic } => {
                let _ = writeln!(ctor_lookup_mat, "    (void)inline_pic_get_own_props(cage, vm->global_obj, &ics[{ic}u], &v_{dst});");
            }
            PrefixStep::Prop { dst, obj, ic } => {
                let _ = writeln!(
                    ctor_lookup_mat,
                    "    {{ uint32_t _p = (uint32_t)v_{obj}; if (cage[_p] == CELL_CLOSURE) _p = rd_u32(cage + _p + 16u); (void)inline_pic_get_own_props(cage, _p, &ics[{ic}u], &v_{dst}); }}"
                );
            }
            _ => {}
        }
    }
    let _ = writeln!(
        out,
        "static __attribute__((cold, noinline, unused)) int {prefix}_fe_materialize_{id}(VmState *vm, CallFrame *fp) {{
    {prefix}_fe_bail_{id} *st = &{prefix}_fe_st_{id};
    FuncExecMeta *cfm = &vm->funcs[{id}u];
    const Pic4 *ics = cfm->ics;
    uint8_t *cage = vm->cage_base;
    vm->fuel_budget_left = st->budget;
    uint64_t *_nr = fp->regs;
    for (uint32_t _i = 0u; _i < {nregs}u; _i++) _nr[_i] = ETAG_UNDEFINED;
    _nr[0] = st->a0;
    _nr[{tv}] = fp->this_val;
{pre_unpack}    _nr[{d0}] = st->d_val[0] == SV_EMPTY ? ETAG_UNDEFINED : (st->d_val[0] == SV_NULL ? ETAG_NULL : (PTAG_OBJECT | st->d_val[0]));
    _nr[{d1}] = st->d_val[1] == SV_EMPTY ? ETAG_UNDEFINED : (st->d_val[1] == SV_NULL ? ETAG_NULL : (PTAG_OBJECT | st->d_val[1]));
    vm->fp = fp;
{ctor_lookup_mat}    uint64_t _dummy = ETAG_UNDEFINED;
    if (!{prefix}_pair(vm, vm->cage_base, v_{cr_res}, ETAG_NULL, ETAG_NULL, &_dummy)) {{
        uint64_t _ca[2] = {{ ETAG_NULL, ETAG_NULL }};
        _dummy = ibex_slow_construct(vm, v_{cr_res}, _ca, 2u);
        if (vm->status != DISPATCH_OK) return 0;
    }}
    _nr[{da}] = _dummy;
    if (st->d_val[0] != SV_EMPTY) {{
        (void)ibex_slow_put_by_id(vm, _nr[{da}], _nr[{d0}], {w0}u, &cfm->ics[{w0_ic}u]);
        if (vm->status != DISPATCH_OK) return 0;
    }}
    if (st->d_val[1] != SV_EMPTY) {{
        (void)ibex_slow_put_by_id(vm, _nr[{da}], _nr[{d1}], {w1}u, &cfm->ics[{w1_ic}u]);
        if (vm->status != DISPATCH_OK) return 0;
    }}
    _nr[{d0}] = ETAG_UNDEFINED;
    _nr[{d1}] = ETAG_UNDEFINED;
{patch_sentinels}    vm->fp = fp;
    vm->cur_ip = cfm->code + st->miss_pc;
    vm->paused_regs = _nr;
    vm->paused_ics = cfm->ics;
    return 1;
}}
static __attribute__((noinline, unused)) int {prefix}_fe_ty_{id}(
    VmState * __restrict vm, uint8_t * __restrict cage, uint32_t tv, uint32_t a0, uint32_t *budget_io) {{
    uint32_t budget = *budget_io;
    if (__builtin_expect(!sv_is_fraction(a0) || vm->gc_stress ||
        vm->fuel_remaining_u64 != UINT64_MAX, 0)) return 0;
    const FuncExecMeta *fm = &vm->funcs[{id}u];
    const Pic4 *ics = fm->ics;
    if (__builtin_expect(!ics || !vm->funcs[{pred_id}u].ics || vm->funcs[{pred_id}u].aot_fn != {prefix}_fn_{pred_id}, 0)) return 0;
    {prefix}_fe_cache_{id} *_fc = &{prefix}_fe_c_{id};
    if (__builtin_expect(!(_fc->ok && _fc->vm == vm && _fc->cage == cage &&
        vm->proto_epoch == _fc->ep && vm->global_obj == _fc->gobj && vm->cur_module_id == _fc->mod), 0)) {{
        if (!{prefix}_fe_ctor_slow_{id}(vm, cage, ics)) return 0;
    }} else if (__builtin_expect(rd_u32(cage + _fc->pv0) != SV_NULL || rd_u32(cage + _fc->pv1) != SV_NULL, 0)) return 0;
    uint8_t *to = cage + tv;
    uint64_t th; memcpy(&th, to, 8);
    uint32_t tsh = (uint32_t)(th >> 32), root_slot = _fc->root_sl;
    if (__builtin_expect(!tsh || !_fc->ok || tsh != _fc->root_sh, 0)) {{
        uint32_t tic = ((uint32_t)th) >> 16;
        const PicEntry *rpe = &vm->funcs[{pred_id}u].ics[{root_slot_ic}u].entries[0];
        if (rpe->shape_id != tsh) {{
            if (rpe[1].shape_id == tsh) rpe = &rpe[1];
            else return 0;
        }}
        if (!tsh || (rpe->kind_epoch & 0xffu) != PIC_OWN_INLINE || rpe->slot >= tic) return 0;
        root_slot = rpe->slot;
        if (_fc->ok) {{ _fc->root_sh = tsh; _fc->root_sl = root_slot; }}
    }}
    uint32_t rsv; memcpy(&rsv, to + OFF_OBJ_SLOTS + root_slot * 4u, 4);
    if (__builtin_expect((rsv & STAG_MASK) != STAG_OBJECT || rsv == 0u, 0)) return 0;
    uint32_t field_frac_0 = a0;
    uint32_t sh0 = ics[{seed}u].entries[0].shape_id, sh1 = ics[{seed}u].entries[1].shape_id;
    if (__builtin_expect(!sh0, 0)) return 0;
    if (!sh1) sh1 = sh0;
    if (__builtin_expect(sh0 != _fc->sh0 || sh1 != _fc->sh1, 0)) {{
        if (!{prefix}_fe_slots_slow_{id}(ics, sh0, sh1)) return 0;
    }}",
        w0_ic = ft.w0_ic,
        w1_ic = ft.w1_ic,
        da = ft.dummy_anchor,
        tv = ft.tv,
        pred_id = ft.pred_id,
        root_slot_ic = ft.root_slot_ic,
    );
    for (idx, &atom) in slot_atoms.iter().enumerate() {
        let _ = writeln!(
            out,
            "    uint32_t s{atom}a = _fc->slots[{}], s{atom}b = _fc->slots[{}];",
            idx * 2,
            idx * 2 + 1
        );
    }
    let _ = writeln!(
        out,
        "    uint32_t maxslot = _fc->maxslot;
    uint32_t _cap = rd_u32(cage + rsv) >> 16;
    if (__builtin_expect(maxslot >= _cap, 0)) return 0;
    if (__builtin_expect(budget <= 4u, 0)) {{
        uint32_t grant = ibex_aot_refill_fuel(vm, budget, 4u);
        if (!grant) return 0;
        /* An unmodified traversal can still return 0 and restart at entry. */
        *budget_io = budget = grant;
    }}
    uint64_t field_mask = ~(uint64_t)FLAG_REMEMBERED, field_delta = (uint64_t)(sh0 ^ sh1) << 32;
    uint64_t field_expected = ((uint64_t)sh0 << 32) | (_cap << 16) | CELL_OBJECT;
    uint32_t field_young = vm->nursery_start, field_span = vm->nursery_size;
    uint32_t _d_{w0} = SV_EMPTY, _d_{w1} = SV_EMPTY;
    int _mutated = 0;
    uint32_t _bail_pc = {start}u;
    budget -= 2u;"
    );
    for &r in &active_regs {
        let init = if r == ft.root_reg {
            "rsv"
        } else if ft.cursor_sentinels.contains(&r) {
            "0u"
        } else {
            "SV_UNDEFINED"
        };
        let _ = writeln!(out, "    uint32_t r{r} = {init};");
    }
    emit_fast_body(out, ft);
    emit_fast_exit(out, ft);
    let _ = writeln!(
        out,
        "    memcpy(to + OFF_OBJ_SLOTS + root_slot * 4u, &r{rr}, 4);
    if (__builtin_expect(((r{rr} - field_young) < field_span) & ((tv - field_young) >= field_span), 0)) {{
        if (r{rr} != SV_NULL && !(rd_u32(to) & FLAG_REMEMBERED)) ibex_slow_write_barrier(vm, tv);
    }}
    *budget_io = budget;
    return 1;"
    );
    for &pc in &miss_pcs {
        let _ = writeln!(out, "fe_miss_{pc}: _bail_pc = {pc}u; goto fe_bail;");
    }
    let _ = writeln!(
        out,
        "fe_bail:
    if (!_mutated) return 0;
    {prefix}_fe_bail_{id} *_st = &{prefix}_fe_st_{id};
    _st->miss_pc = _bail_pc;
    _st->budget = budget;
    _st->a0 = unpack_sv(cage, a0);
    _st->d_val[0] = _d_{w0}; _st->d_val[1] = _d_{w1};"
    );
    for &r in &active_regs {
        let _ = writeln!(out, "    _st->sv_regs[{r}] = r{r};");
    }
    out.push_str("    return 2;\n}\n");
    true
}

fn emit_fast_body(out: &mut String, ft: &FastTraversal<'_>) {
    let fl = &ft.fl;
    let start = fl.body[0].pc;
    let mut facts = Facts::default();
    facts.fracs.insert(0, "field_frac_0".to_owned());
    let links: BTreeSet<(u8, u16)> = fl
        .body
        .iter()
        .filter_map(|i| match i.op {
            GetById { obj, dst, atom, .. } if dst == obj && fl.writes.contains(&atom) => Some((obj, atom)),
            _ => None,
        })
        .collect();
    for &(obj, atom) in &links {
        let _ = writeln!(out, "    uint32_t link_{obj}_{atom} = SV_UNDEFINED;");
    }
    let mut incoming = BTreeMap::<usize, Facts>::new();
    let mut fallthrough = true;
    for (i, op) in fl.body.iter().enumerate() {
        if let Some(from) = incoming.remove(&op.pc) {
            if fallthrough {
                facts.join(&from);
            } else {
                facts = from;
            }
        } else if !fallthrough {
            facts = Facts::default();
            facts.fracs.insert(0, "field_frac_0".to_owned());
        }
        let numeric = match op.op {
            GetById { dst, obj, atom, .. }
                if !fl.writes.contains(&atom)
                    && !facts.reads.contains_key(&(obj, atom))
                    && fl.body.get(i + 1).is_some_and(|next| {
                        matches!(next.op, JLess { a, b, .. } | Lt { a, b, .. } | Gt { a, b, .. } if a == dst || b == dst)
                    }) =>
            {
                Some(dst)
            }
            _ => None,
        };
        emit_fast_op(out, ft, op, &facts, i, numeric.is_some(), false);
        facts.advance(op);
        match op.op {
            GetById { obj, dst, atom, .. } if obj != dst && links.contains(&(obj, atom)) => {
                let _ = writeln!(out, "    link_{obj}_{atom} = r{dst};");
                facts.links.insert((obj, atom));
            }
            PutById { obj, atom, val, .. } => {
                facts.links.retain(|&(_, key)| key == atom);
                for &(base, _) in &facts.links {
                    if obj != base {
                        let _ = write!(out, "    if (r{obj} == r{base}) ");
                    }
                    let _ = writeln!(out, "    link_{base}_{atom} = r{val};");
                }
            }
            _ => {}
        }
        if let Some(dst) = numeric {
            facts.fracs.insert(dst, format!("field_fsv_{}", op.pc));
        }
        if let Some(t) = op.op.jump_target() {
            incoming
                .entry(t)
                .and_modify(|f| f.join(&facts))
                .or_insert_with(|| facts.clone());
        }
        fallthrough = !matches!(op.op, Jmp { .. } | Jmp32 { .. });
    }
    let _ = writeln!(
        out,
        "fe_{backedge}: ;
    if (__builtin_expect(--budget <= 1u, 0)) {{
        uint32_t _nb = ibex_aot_refill_fuel(vm, budget, 64u);
        if (__builtin_expect(!_nb, 0)) goto fe_miss_{start};
        budget = _nb;
    }}
    goto fe_{start};",
        backedge = fl.backedge,
    );
}

fn emit_fast_exit(out: &mut String, ft: &FastTraversal<'_>) {
    let mut facts = Facts::default();
    for (i, op) in ft.fl.exit.iter().enumerate() {
        if i == 0 && ft.noop_zero_hop {
            let _ = writeln!(out, "fe_{}: ;", op.pc);
            let zeros: String = ft.cursor_sentinels.iter().map(|r| format!(" && r{r} == 0u")).collect();
            let _ = writeln!(
                out,
                "    if (__builtin_expect(!_mutated{zeros}, 0)) {{ *budget_io = budget; return 1; }}"
            );
            emit_fast_op_body(out, ft, op, &facts, i, false, true);
        } else {
            emit_fast_op(out, ft, op, &facts, i, false, true);
        }
        facts.advance(op);
    }
}

fn emit_fast_op(
    out: &mut String,
    ft: &FastTraversal<'_>,
    inst: &Inst,
    facts: &Facts,
    index: usize,
    numeric: bool,
    in_exit: bool,
) {
    let _ = writeln!(out, "fe_{}: ;", inst.pc);
    emit_fast_op_body(out, ft, inst, facts, index, numeric, in_exit);
}

fn emit_fast_op_body(
    out: &mut String,
    ft: &FastTraversal<'_>,
    inst: &Inst,
    facts: &Facts,
    index: usize,
    numeric: bool,
    in_exit: bool,
) {
    let fl = &ft.fl;
    let pc = inst.pc;
    let target = inst
        .op
        .jump_target()
        .map(|t| format!("fe_{t}"))
        .unwrap_or_default();
    match inst.op {
        GetById { dst, obj, atom, .. } if in_exit && obj == ft.dummy_anchor => {
            let _ = writeln!(out, "    r{dst} = (_d_{atom} == SV_EMPTY) ? SV_NULL : _d_{atom};");
        }
        PutById { obj, atom, val, .. } if ft.cursor_sentinels.contains(&obj) => {
            let _ = writeln!(
                out,
                "    {{
        uint32_t _sv = r{val};
        if (__builtin_expect(_sv != SV_NULL && ((_sv & STAG_MASK) != STAG_OBJECT || !_sv), 0)) goto fe_miss_{pc};
        if (r{obj} == 0u) {{
            _d_{atom} = _sv;
        }} else {{
            uint8_t *o = cage + r{obj};
            uint64_t h; memcpy(&h, o, 8);
            uint64_t hx = (h & field_mask) ^ field_expected;
        if (__builtin_expect((hx != 0u) & (hx != field_delta), 0)) goto fe_miss_{pc};
            uint32_t _sh = (uint32_t)(h >> 32);
            uint32_t slot = _sh == sh0 ? s{atom}a : s{atom}b;
            memcpy(o + OFF_OBJ_SLOTS + slot * 4u, &_sv, 4);
            _mutated = 1;
            if (__builtin_expect(((_sv - field_young) < field_span) & ((r{obj} - field_young) >= field_span), 0)) {{
                if (_sv != SV_NULL && !(rd_u32(o) & FLAG_REMEMBERED)) ibex_slow_write_barrier(vm, r{obj});
            }}
        }}
    }}"
            );
        }
        GetById { obj, atom, .. } | PutById { obj, atom, .. } => {
            if let GetById { dst, .. } = inst.op
                && dst == obj
                && facts.links.contains(&(obj, atom))
            {
                let _ = writeln!(out, "    r{dst} = link_{obj}_{atom};");
                return;
            }
            if let GetById { dst, .. } = inst.op
                && let Some(&r) = facts.reads.get(&(obj, atom))
            {
                if dst != r {
                    let _ = writeln!(out, "    r{dst} = r{r};");
                }
                return;
            }
            if numeric {
                let _ = writeln!(out, "    uint32_t field_fsv_{pc};");
            }
            let proof = facts.checked.get(&obj).copied().unwrap_or(pc);
            if proof == pc {
                let _ = writeln!(out, "    uint32_t shape_{pc};");
            }
            out.push_str("    {\n");
            if proof == pc {
                let _ = writeln!(
                    out,
                    "        if (__builtin_expect((r{obj} & STAG_MASK) != STAG_OBJECT || !r{obj}, 0)) goto fe_miss_{pc};"
                );
            }
            let _ = writeln!(out, "        uint8_t *o = cage + r{obj};");
            if proof == pc {
                let _ = writeln!(
                    out,
                    "        uint64_t h; memcpy(&h, o, 8);
        shape_{pc} = (uint32_t)(h >> 32);
        uint64_t hx = (h & field_mask) ^ field_expected;
        if (__builtin_expect((hx != 0u) & (hx != field_delta), 0)) goto fe_miss_{pc};"
                );
            }
            if !fl.writes.contains(&atom) {
                let _ = writeln!(out, "        uint32_t slot = s{atom}a;");
            } else {
                let _ = writeln!(out, "        uint32_t slot = shape_{proof} == sh0 ? s{atom}a : s{atom}b;");
            }
            let _ = writeln!(out, "        uint8_t *addr = o + OFF_OBJ_SLOTS + slot * 4u;\n        uint32_t sv;");
            match inst.op {
                GetById { dst, .. } if fl.writes.contains(&atom) => {
                    let _ = writeln!(
                        out,
                        "        memcpy(&sv, addr, 4);
        if (__builtin_expect(sv != SV_NULL && ((sv & STAG_MASK) != STAG_OBJECT || !sv), 0)) goto fe_miss_{pc};
        r{dst} = sv;"
                    );
                }
                GetById { .. } if numeric => {
                    let _ = writeln!(
                        out,
                        "        memcpy(&sv, addr, 4);
        if (__builtin_expect(!sv_is_fraction(sv), 0)) goto fe_miss_{pc};
        field_fsv_{pc} = sv;"
                    );
                }
                GetById { dst, .. } => {
                    let _ = writeln!(
                        out,
                        "        memcpy(&sv, addr, 4);
        if (__builtin_expect(sv == SV_EMPTY, 0)) goto fe_miss_{pc};
        r{dst} = sv;"
                    );
                }
                PutById { val, .. } => {
                    let _ = writeln!(
                        out,
                        "        sv = r{val};
        if (__builtin_expect(sv != SV_NULL && ((sv & STAG_MASK) != STAG_OBJECT || !sv), 0)) goto fe_miss_{pc};
        memcpy(addr, &sv, 4);
        _mutated = 1;
        if (__builtin_expect(((sv - field_young) < field_span) & ((r{obj} - field_young) >= field_span), 0)) {{
            if (sv != SV_NULL && !(rd_u32(o) & FLAG_REMEMBERED)) ibex_slow_write_barrier(vm, r{obj});
        }}"
                    );
                }
                _ => unreachable!(),
            }
            out.push_str("    }\n");
        }
        Mov { dst, src } => {
            let _ = writeln!(out, "    r{dst} = r{src};");
        }
        JTrue { cond, .. } | JFalse { cond, .. } => {
            let neg = if matches!(inst.op, JFalse { .. }) { "!" } else { "" };
            let prev = index.checked_sub(1).map(|i| fl.body[i].op);
            let test = match prev.filter(|_| !fl.body.iter().any(|i| i.op.jump_target() == Some(pc))) {
                Some(GetById { dst, atom, .. }) if dst == cond && fl.writes.contains(&atom) => {
                    format!("(r{cond} != SV_NULL)")
                }
                Some(Gt { dst, .. } | Lt { dst, .. }) if dst == cond => format!("(r{cond} == SV_TRUE)"),
                _ => format!("inline_truthy(vm, cage, unpack_sv(cage, r{cond}))"),
            };
            let _ = writeln!(out, "    if ({neg}{test}) goto {target};");
        }
        Jmp { .. } | Jmp32 { .. } => {
            let _ = writeln!(out, "    goto {target};");
        }
        JLess { a, b, .. } | Lt { a, b, .. } | Gt { a, b, .. } => {
            let lhs = &facts.fracs[&a];
            let rhs = &facts.fracs[&b];
            if let Lt { dst, .. } | Gt { dst, .. } = inst.op {
                let cmp = if matches!(inst.op, Gt { .. }) { ">" } else { "<" };
                let _ = writeln!(out, "    r{dst} = ({lhs} {cmp} {rhs}) ? SV_TRUE : SV_FALSE;");
            } else {
                let _ = writeln!(out, "    if ({lhs} < {rhs}) goto {target};");
            }
        }
        _ => unreachable!(),
    }
}
