//! Loop-invariant `TypedArray` backing-pointer hoisting for `ibex-aot`.
//!
//! For natural loops with loop-invariant `TypedArray` registers accessed via `GetByVal`/`PutByVal`,
//! resolves the non-resizable `ArrayBuffer`, EPT backing pointer, clamped element length, and
//! element kind once per loop entry (re-validating lazily after any call/getter/slow-path that
//! could detach or freeze the buffer).

use crate::analyze::{DecodedOp, FuncAnalysis, op_use_def};
use std::collections::BTreeSet;
use std::fmt::Write;

#[derive(Copy, Clone, Debug)]
pub(crate) struct HoistedTaSlot {
    pub obj_reg: u8,
    pub needs_rw: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct HoistedTaLoop {
    pub id: usize,
    pub slots: Vec<HoistedTaSlot>,
}

/// Per-function loop-invariant `TypedArray` hoisting plan.
pub(crate) struct TaOptPlan {
    pub loops: Vec<HoistedTaLoop>,
    /// For each instruction index, `Some((loop_id, slot_idx))` if it is a hoisted `GetByVal`/`PutByVal`.
    pub sites: Vec<Option<(usize, usize)>>,
    /// Bitmask of hoisted loop IDs active at each instruction index (for invalidation).
    pub active_loop_mask: Vec<u64>,
    /// Bitmask of hoisted loop IDs to reset before `L_pc_{top_pc}:` (fallthrough preheader).
    pub reset_before_label: Vec<u64>,
    /// Bitmask of hoisted loop IDs to reset after `L_pc_{pc}:` (external jump to `top_pc`).
    pub reset_after_label: Vec<u64>,
}

impl TaOptPlan {
    pub fn empty(n: usize) -> Self {
        Self {
            loops: Vec::new(),
            sites: vec![None; n],
            active_loop_mask: vec![0; n],
            reset_before_label: vec![0; n],
            reset_after_label: vec![0; n],
        }
    }
}

pub(crate) fn plan_ta_opt(fa: &FuncAnalysis) -> TaOptPlan {
    let n = fa.insts.len();
    let mut plan = TaOptPlan::empty(n);
    if n == 0 {
        return plan;
    }
    let nregs = fa.meta.num_regs;
    // Skip registers whose every definition in the function is provably non-TypedArray
    // (plain array/object literals, primitives, closures) so loops over plain `CELL_ARRAY`s
    // keep the inline array fast path instead of dead TypedArray hoisting + OOL fallback.
    let mut may_be_ta = crate::analyze::RegSet::EMPTY;
    for r in 0..fa.meta.num_params.min(nregs).min(256) {
        may_be_ta.insert(r as u8);
    }
    for inst in &fa.insts {
        let (_, defs) = op_use_def(inst.op, nregs);
        if defs.is_empty() {
            continue;
        }
        let definitely_non_ta = matches!(
            inst.op,
            DecodedOp::LoadUndef(_)
                | DecodedOp::LoadNull(_)
                | DecodedOp::LoadTrue(_)
                | DecodedOp::LoadFalse(_)
                | DecodedOp::LoadZero(_)
                | DecodedOp::LoadI8 { .. }
                | DecodedOp::LoadI32 { .. }
                | DecodedOp::LoadConstF64 { .. }
                | DecodedOp::LoadStr { .. }
                | DecodedOp::LoadGlobal(_)
                | DecodedOp::NewObject { .. }
                | DecodedOp::NewObjectWithBuffer { .. }
                | DecodedOp::NewObjectWithProto { .. }
                | DecodedOp::NewArray { .. }
                | DecodedOp::NewArrayWithBuffer { .. }
                | DecodedOp::NewRestArray { .. }
                | DecodedOp::NewClosure { .. }
        );
        if !definitely_non_ta {
            may_be_ta = may_be_ta.union(defs);
        }
    }
    let mut claimed = BTreeSet::new();

    for (back_idx, inst) in fa.insts.iter().enumerate() {
        if plan.loops.len() >= 8 {
            break;
        }
        let Some(target_pc) = inst.op.jump_target() else {
            continue;
        };
        if target_pc >= inst.pc {
            continue;
        }
        let Some(&top_idx) = fa.pc_to_idx.get(&target_pc) else {
            continue;
        };
        if top_idx == 0 || fa.counted_loops.contains_key(&target_pc) {
            continue;
        }
        if (top_idx..=back_idx).any(|idx| claimed.contains(&idx)) {
            continue;
        }
        let top_pc = fa.insts[top_idx].pc;
        let back_pc = fa.insts[back_idx].pc;

        // Reject irreducible loops and loops containing exception handler targets.
        let mut has_mid_jump = false;
        let mut entry_jumps = Vec::new();
        for (idx, other) in fa.insts.iter().enumerate() {
            if idx >= top_idx && idx <= back_idx {
                continue;
            }
            if let Some(t) = other.op.jump_target() {
                if t == top_pc {
                    entry_jumps.push(idx);
                } else if t > top_pc && t <= back_pc {
                    has_mid_jump = true;
                    break;
                }
            }
        }
        if has_mid_jump
            || fa
                .handlers
                .iter()
                .any(|h| (h.handler_pc as usize) >= top_pc && (h.handler_pc as usize) <= back_pc)
        {
            continue;
        }

        // Collect all registers modified anywhere inside the loop.
        let mut loop_defs = crate::analyze::RegSet::EMPTY;
        for idx in top_idx..=back_idx {
            let (_, defs) = op_use_def(fa.insts[idx].op, nregs);
            loop_defs = loop_defs.union(defs);
        }

        // Find loop-invariant `obj` registers accessed via `GetByVal`/`PutByVal`.
        let mut slots: Vec<HoistedTaSlot> = Vec::new();
        let mut loop_sites: Vec<(usize, usize)> = Vec::new();
        for idx in top_idx..=back_idx {
            let (obj, is_put) = match fa.insts[idx].op {
                DecodedOp::GetByVal { obj, .. } => (obj, false),
                DecodedOp::PutByVal { obj, .. } => (obj, true),
                _ => continue,
            };
            if loop_defs.contains(obj) || !may_be_ta.contains(obj) {
                continue;
            }
            if let Some(pos) = slots.iter().position(|s| s.obj_reg == obj) {
                if is_put {
                    slots[pos].needs_rw = true;
                }
                loop_sites.push((idx, pos));
            } else if slots.len() < 4 {
                let pos = slots.len();
                slots.push(HoistedTaSlot {
                    obj_reg: obj,
                    needs_rw: is_put,
                });
                loop_sites.push((idx, pos));
            }
        }
        if loop_sites.is_empty() {
            continue;
        }

        let loop_id = plan.loops.len();
        let bit = 1u64 << loop_id;
        plan.loops.push(HoistedTaLoop { id: loop_id, slots });
        for (idx, s) in loop_sites {
            plan.sites[idx] = Some((loop_id, s));
        }
        for idx in top_idx..=back_idx {
            claimed.insert(idx);
            plan.active_loop_mask[idx] |= bit;
        }
        plan.reset_before_label[top_idx] |= bit;
        for ej in entry_jumps {
            plan.reset_after_label[ej] |= bit;
        }
    }

    plan
}

/// Emit module-level static helpers shared by all hoisted `TypedArray` loops.
pub(crate) fn emit_ta_hoist_helpers(out: &mut String, prefix: &str) {
    let _ = writeln!(
        out,
        "static __attribute__((noinline, unused)) int {prefix}_ta_hoist_resolve(const VmState *vm, const uint8_t *cage, uint64_t ov, int needs_rw, uint8_t **out_dp, uint32_t *out_len, uint16_t *out_tk) {{"
    );
    let _ = writeln!(out, "    if (__builtin_expect((ov & PTAG_MASK) != PTAG_OBJECT, 0)) return 0;");
    let _ = writeln!(out, "    const uint8_t *o = cage + (uint32_t)ov; uint32_t m, len; memcpy(&m, o, 4); memcpy(&len, o + 4, 4);");
    let _ = writeln!(out, "    if (__builtin_expect((m & 0xffu) != CELL_TYPED_ARRAY || (m & FLAG_TA_AUTO_LEN) != 0u || (needs_rw && (m & FLAG_FROZEN) != 0u), 0)) return 0;");
    let _ = writeln!(out, "    uint16_t tk = (uint16_t)(m >> 16); if (__builtin_expect(tk > 8u, 0)) return 0;");
    let _ = writeln!(out, "    uint32_t ab_off, ta_h; memcpy(&ab_off, o + 8, 4); memcpy(&ta_h, o + 24, 4);");
    let _ = writeln!(out, "    if (__builtin_expect(ab_off == 0u || ta_h == 0u, 0)) return 0;");
    let _ = writeln!(out, "    const uint8_t *ab = cage + ab_off; uint32_t ab_m, ab_h; memcpy(&ab_m, ab, 4); memcpy(&ab_h, ab + 16, 4);");
    let _ = writeln!(out, "    if (__builtin_expect((ab_m & 0xffu) != CELL_ARRAY_BUFFER || (ab_m & (FLAG_AB_RESIZABLE | FLAG_AB_SHARED)) != 0u || ab_h != ta_h, 0)) return 0;");
    let _ = writeln!(out, "    uint8_t *dp = NULL; uint32_t avail = 0u;");
    let _ = writeln!(out, "    if (needs_rw) {{ if (!ept_resolve_typed_array_rw(vm, o, &dp, &avail)) return 0; }}");
    let _ = writeln!(out, "    else {{ const uint8_t *cdp = NULL; if (!ept_resolve_typed_array_ro(vm, o, &cdp, &avail)) return 0; dp = (uint8_t *)cdp; }}");
    let _ = writeln!(out, "    uint32_t sh = (tk <= 2u) ? 0u : ((tk <= 4u) ? 1u : ((tk <= 7u) ? 2u : 3u));");
    let _ = writeln!(out, "    uint32_t max_e = avail >> sh;");
    let _ = writeln!(out, "    *out_dp = dp; *out_len = (len < max_e) ? len : max_e; *out_tk = tk; return 1;");
    let _ = writeln!(out, "}}");

    let _ = writeln!(
        out,
        "static __attribute__((always_inline, unused)) inline uint64_t {prefix}_ta_hoist_load(const uint8_t *dp, uint16_t tk, uint32_t idx) {{"
    );
    let _ = writeln!(out, "    double dv;");
    let _ = writeln!(out, "    if (__builtin_expect(tk == 0u || tk == 2u, 1)) {{ dv = (double)dp[idx]; }}");
    let _ = writeln!(out, "    else if (tk == 6u) {{ uint32_t uv; memcpy(&uv, dp + (size_t)idx * 4u, 4); dv = (double)uv; }}");
    let _ = writeln!(out, "    else if (tk == 4u) {{ uint16_t uv; memcpy(&uv, dp + (size_t)idx * 2u, 2); dv = (double)uv; }}");
    let _ = writeln!(out, "    else if (tk == 5u) {{ int32_t iv; memcpy(&iv, dp + (size_t)idx * 4u, 4); dv = (double)iv; }}");
    let _ = writeln!(out, "    else if (tk == 3u) {{ int16_t iv; memcpy(&iv, dp + (size_t)idx * 2u, 2); dv = (double)iv; }}");
    let _ = writeln!(out, "    else if (tk == 1u) {{ dv = (double)(int8_t)dp[idx]; }}");
    let _ = writeln!(out, "    else if (tk == 7u) {{ float fv; memcpy(&fv, dp + (size_t)idx * 4u, 4); return f64_to_u64((double)fv); }}");
    let _ = writeln!(out, "    else {{ memcpy(&dv, dp + (size_t)idx * 8u, 8); return f64_to_u64(dv); }}");
    let _ = writeln!(out, "    uint64_t u; memcpy(&u, &dv, 8); return u;");
    let _ = writeln!(out, "}}");

    let _ = writeln!(
        out,
        "static __attribute__((always_inline, unused)) inline void {prefix}_ta_hoist_store(uint8_t *dp, uint16_t tk, uint32_t idx, double dv) {{"
    );
    let _ = writeln!(out, "    if (__builtin_expect(tk == 0u, 1)) {{ dp[idx] = (uint8_t)js_to_i32(dv); }}");
    let _ = writeln!(out, "    else if (tk == 6u) {{ uint32_t uv = (uint32_t)js_to_i32(dv); memcpy(dp + (size_t)idx * 4u, &uv, 4); }}");
    let _ = writeln!(out, "    else if (tk == 4u) {{ uint16_t uv = (uint16_t)js_to_i32(dv); memcpy(dp + (size_t)idx * 2u, &uv, 2); }}");
    let _ = writeln!(out, "    else if (tk == 5u) {{ int32_t iv = js_to_i32(dv); memcpy(dp + (size_t)idx * 4u, &iv, 4); }}");
    let _ = writeln!(out, "    else if (tk == 3u) {{ int16_t iv = (int16_t)js_to_i32(dv); memcpy(dp + (size_t)idx * 2u, &iv, 2); }}");
    let _ = writeln!(out, "    else if (tk == 1u) {{ dp[idx] = (uint8_t)(int8_t)js_to_i32(dv); }}");
    let _ = writeln!(out, "    else if (tk == 2u) {{ uint8_t cv; if (!(dv > 0.0)) cv = 0u; else if (dv >= 255.0) cv = 255u; else {{ double f = floor(dv), diff = dv - f; int iv = (int)f; if (diff > 0.5 || (diff == 0.5 && (iv & 1) != 0)) iv++; cv = (uint8_t)iv; }} dp[idx] = cv; }}");
    let _ = writeln!(out, "    else if (tk == 7u) {{ float fv = f64_to_f32_safe(dv); memcpy(dp + (size_t)idx * 4u, &fv, 4); }}");
    let _ = writeln!(out, "    else {{ memcpy(dp + (size_t)idx * 8u, &dv, 8); }}");
    let _ = writeln!(out, "}}\n");
}

pub(crate) fn emit_ta_decls(out: &mut String, plan: &TaOptPlan) {
    for lp in &plan.loops {
        let id = lp.id;
        let _ = writeln!(out, "    uint32_t _tah_ok_{id} = 0u;");
        for (s, _) in lp.slots.iter().enumerate() {
            let _ = writeln!(
                out,
                "    uint8_t *_tah_dp_{id}_{s} = NULL; uint32_t _tah_len_{id}_{s} = 0u; uint16_t _tah_tk_{id}_{s} = 0u;"
            );
        }
    }
}

pub(crate) fn emit_ta_preheader(out: &mut String, plan: &TaOptPlan, inst_idx: usize) {
    let mut m = plan.reset_before_label[inst_idx];
    while m != 0 {
        let id = m.trailing_zeros();
        m &= m - 1;
        let _ = writeln!(out, "    _tah_ok_{id} = 0u;");
    }
}

pub(crate) fn emit_ta_entry_reset(out: &mut String, plan: &TaOptPlan, inst_idx: usize) {
    let mut m = plan.reset_after_label[inst_idx];
    while m != 0 {
        let id = m.trailing_zeros();
        m &= m - 1;
        let _ = writeln!(out, "    _tah_ok_{id} = 0u;");
    }
}

pub(crate) fn emit_ta_invalidate(out: &mut String, plan: &TaOptPlan, inst_idx: usize) {
    let mut m = plan.active_loop_mask[inst_idx];
    while m != 0 {
        let id = m.trailing_zeros();
        m &= m - 1;
        let _ = write!(out, " _tah_ok_{id} = 0u;");
    }
}

// @ref LLP 0004#typed-array-filters — execute only complete, taken backedges.
// A predicate can read multiple views, including views sharing the output buffer.
// Only scratch registers change before the final store, so a failed bounds check
// can retry the current iteration without rolling back effects or live values.
pub(crate) fn emit_filter(
    out: &mut String,
    fa: &FuncAnalysis,
    top: usize,
    prefix: &str,
) -> Option<()> {
    use crate::analyze::{DecodedOp::*, RegSet};
    let pc = fa.insts[top].pc;
    let back = fa.insts[top..]
        .iter()
        .take(48)
        .position(|i| matches!(i.op, IncAndJLessN { target, .. } if target == pc))?
        + top;
    let IncAndJLessN { ra, rb, .. } = fa.insts[back].op else {
        return None;
    };
    if back < top + 3 || !fa.handlers.is_empty() || ra == rb {
        return None;
    }
    let PutByVal {
        obj: output,
        key: count,
        val,
    } = fa.insts[back - 2].op
    else {
        return None;
    };
    if !matches!(fa.insts[back-1].op, AddI8N { dst, src, imm: 1 } if dst == count && src == count)
        || fa.label_pcs.contains(&fa.insts[back - 1].pc)
        || count == ra
        || count == rb
    {
        return None;
    }
    let mut arrays = RegSet::EMPTY;
    arrays.insert(output);
    let mut ordered = RegSet::EMPTY;
    let mut numbers = RegSet::EMPTY;
    let mut scratch = RegSet::EMPTY;
    let live = fa.live_in[top];
    let mut body = String::new();
    let mut labels = BTreeSet::new();
    let mut guards = String::new();
    for idx in top..back {
        let inst = &fa.insts[idx];
        if let Some(t) = inst.op.jump_target() {
            if t <= inst.pc || t > fa.insts[back].pc {
                return None;
            }
            labels.insert(t);
        }
        let (mut uses, defs) = op_use_def(inst.op, fa.meta.num_regs);
        if idx < back - 2 && !defs.intersect(live).is_empty() {
            return None;
        }
        if let GetByVal { obj, key, dst } = inst.op {
            // Predict the common representation once per chunk. A miss
            // still uses the same filter with runtime element kinds.
            if matches!(fa.insts[idx+1].op,
                Ge {a,..} | Gt {a,..} | Le {a,..} | Lt {a,..} | JLess {a,..} if a == dst) {
                ordered.insert(obj);
            }
            if obj == key {
                return None;
            }
            uses.remove(obj);
            arrays.insert(obj);
        }
        if idx == back - 2 {
            uses.remove(output);
        }
        numbers.union_with(uses);
        scratch.union_with(defs);
    }
    numbers.insert(ra);
    numbers.insert(rb);
    numbers.insert(count);
    numbers.insert(val);
    if arrays.len() < 2
        || arrays.len() > 4
        || !arrays.intersect(numbers.union(scratch)).is_empty()
    {
        return None;
    }
    let inputs = numbers.intersect(live);
    if !inputs.contains(ra)
        || !inputs.contains(rb)
        || !inputs.contains(count)
        || !numbers.difference(inputs.union(scratch)).is_empty()
    {
        return None;
    }
    let index_store = if val == ra {
        format!("if (k{output} == 6u) memcpy(p{output} + (size_t)x{count} * 4u, &x{ra}, 4); else ")
    } else {
        String::new()
    };
    for idx in top..back - 1 {
        let inst = &fa.insts[idx];
        let here = inst.pc;
        if labels.contains(&here) {
            writeln!(body, "filter_{pc}_{here}: ;").ok()?;
        }
        match inst.op {
            LoadI8 {dst,imm} => writeln!(body, "      x{dst} = {imm};"),
            LoadZero(dst) => writeln!(body, "      x{dst} = 0;"),
            MulN {dst,a,b} => writeln!(body, "      x{dst} = (double)x{a} * x{b};"),
            AddI8N {dst,src,imm} => writeln!(body, "      x{dst} = (double)x{src} + ({imm});"),
            GetByVal {dst,obj,key} => {
                let (stride, offset) = filter_index(fa, top, idx, ra, key)?;
                writeln!(guards, "      if ((uint64_t)(stop - 1u) * {stride}u + {offset}u >= n{obj}) break;").ok()?;
                writeln!(body, "      if (k{obj} == 8u) memcpy(&x{dst}, p{obj} + ((size_t)x{ra} * {stride}u + {offset}u) * 8u, 8);
      else x{dst} = u64_to_f64({prefix}_ta_hoist_load(p{obj}, k{obj}, x{ra} * {stride}u + {offset}u));")
            }
            Ge {dst,a,b} | Gt {dst,a,b} | Le {dst,a,b} | Lt {dst,a,b} if matches!(fa.insts[idx+1].op, JFalse {cond,..} if cond == dst)
                && !fa.live_after[idx+1].contains(dst) && !fa.label_pcs.contains(&fa.insts[idx+1].pc) =>
                {
                let cmp = match inst.op { Ge {..} => ">=", Gt {..} => ">", Le {..} => "<=", _ => "<" };
                writeln!(body, "      x{dst} = x{a} {cmp} x{b};")
            },
            JFalse {cond,target} if idx > top && matches!(fa.insts[idx-1].op, Ge {dst,..} | Gt {dst,..} | Le {dst,..} | Lt {dst,..} if dst == cond) =>
                writeln!(body, "      if (!x{cond}) goto filter_{pc}_{target};"),
            Shl {dst,a,b} => writeln!(body, "      x{dst} = (int32_t)((uint32_t)js_to_i32(x{a}) << ((uint32_t)js_to_i32(x{b}) & 31u));"),
            BitAnd {dst,a,b} => writeln!(body, "      x{dst} = js_to_i32(x{a}) & js_to_i32(x{b});"),
            JStrictEqI8 {a,imm,target} => writeln!(body, "      if ((double)x{a} == {imm}) goto filter_{pc}_{target};"),
            JLess {a,b,target} => writeln!(body, "      if (x{a} < x{b}) goto filter_{pc}_{target};"),
            Jmp {target} => writeln!(body, "      goto filter_{pc}_{target};"),
            PutByVal {..} if idx == back-2 => writeln!(body, "      if (x{count} >= n{output}) break;
      {index_store}{prefix}_ta_hoist_store(p{output}, k{output}, x{count}, u64_to_f64(f64_to_u64(x{val})));
      x{count} += 1;"),
            _ => return None,
        }.ok()?;
    }
    let end = fa.insts[back].pc;
    if !labels.contains(&end) {
        return None;
    }
    writeln!(
        out,
        "    do {{ /* typed array filter */
      if (budget <= 1u || vm->gc_stress) break;"
    )
    .ok()?;
    for r in inputs.iter() {
        if [ra, rb, count].contains(&r) {
            // The unsigned bit comparison also rejects negative zero and NaN.
            writeln!(
                out,
                "      if (r{r} > UINT64_C(0x41dfffffffc00000)) break;
      uint32_t x{r} = (uint32_t)u64_to_f64(r{r});
      if ((double)x{r} != u64_to_f64(r{r})) break;"
            )
            .ok()?;
        } else {
            writeln!(
                out,
                "      if (r{r} >= FIRST_TAG_BITS) break;
      double x{r} = u64_to_f64(r{r});"
            )
            .ok()?;
        }
    }
    for r in scratch.difference(inputs).iter() {
        writeln!(out, "      double x{r} = 0;").ok()?;
    }
    let mut checks = Vec::new();
    let mut constants = String::new();
    for r in arrays.iter() {
        let kind = if ordered.contains(r) { 8 } else { 6 };
        checks.push(format!("k{r} == {kind}u"));
        writeln!(constants, "        const uint16_t k{r} = {kind}u;").ok()?;
        let rw = u8::from(r == output);
        writeln!(out,"      uint8_t *p{r}; uint32_t n{r}; uint16_t k{r};
      if (!{prefix}_ta_hoist_resolve(vm, cage, r{r}, {rw}, &p{r}, &n{r}, &k{r})) break;").ok()?;
    }
    let check = checks.join(" && ");
    let run = format!("      while (x{ra} < stop) {{
{body}filter_{pc}_{end}: x{ra} += 1;
      }}");
    // C labels are scoped to the function, even across nested blocks.
    let specialized = run.replace(&format!("filter_{pc}_"), &format!("filter_fixed_{pc}_"));
    writeln!(
        out,
        "      if (x{ra} + 1u >= x{rb}) break;
      uint32_t start = x{ra}, stop = x{rb} - 1u;
      if (budget <= stop - start) stop = start + (uint32_t)budget - 1u;
{guards}      if ({check}) {{
{constants}{specialized}
      }} else {{
{run}
      }}
      budget -= x{ra} - start;
      r{ra} = f64_to_u64((double)x{ra}); r{count} = f64_to_u64((double)x{count});
    }} while (0);"
    )
    .ok()?;
    Some(())
}

/// Match i * stride + offset within one basic block. The loop bound proves
/// every matched index fits the view, including when a branch skips the load.
fn filter_index(
    fa: &FuncAnalysis,
    top: usize,
    idx: usize,
    counter: u8,
    key: u8,
) -> Option<(u8, u8)> {
    use crate::analyze::DecodedOp::*;
    if key == counter {
        return Some((1, 0));
    }
    let (mul, product, offset) = match fa.insts[idx.checked_sub(1)?].op {
        AddI8N { dst, src, imm } if dst == key && imm >= 0 => (idx.checked_sub(2)?, src, imm as u8),
        _ => (idx - 1, key, 0),
    };
    if mul <= top
        || fa.insts[mul..=idx]
            .iter()
            .any(|i| fa.label_pcs.contains(&i.pc))
    {
        return None;
    }
    let MulN { dst, a, b } = fa.insts[mul].op else {
        return None;
    };
    if dst != product || a != counter {
        return None;
    }
    // A previous access may already have loaded the same stride.
    for j in (top..mul).rev() {
        let inst = &fa.insts[j];
        if op_use_def(inst.op, fa.meta.num_regs).1.contains(b) {
            let LoadI8 { imm, .. } = inst.op else {
                return None;
            };
            return (imm > 0).then_some((imm as u8, offset));
        }
        if fa.label_pcs.contains(&inst.pc) {
            return None;
        }
    }
    None
}
