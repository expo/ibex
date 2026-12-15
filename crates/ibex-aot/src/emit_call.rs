//! Call-site, devirtualized direct-call, and compact-IC AOT C11 emitters.

use super::*;

#[path = "method_wrapper.rs"]
pub(crate) mod method_wrapper;

/// Resolve an offline PGO monomorphic callee `fn_id` for a call instruction at `(pc, len)`.
pub(super) fn resolve_pgo_call_hint(ctx: &EmitCtx<'_>, pc: usize, len: usize) -> Option<u32> {
    ctx.feedback
        .and_then(|fb| fb.mono_callee(ctx.fa.fn_id, pc, len))
        .filter(|cid| {
            ctx.hints.compiled_fns.contains(cid)
                && ctx
                    .view
                    .function_meta(*cid)
                    .is_some_and(|m| (m.flags & ibex_bc::FUNC_FLAG_CLASS_CTOR) == 0)
        })
}

/// Prefer PGO-observed monomorphic callee over static name heuristics for guarded devirtualization.
pub(super) fn resolve_call_hint_with_pgo(
    ctx: &EmitCtx<'_>,
    inst_idx: usize,
    pc: usize,
    len: usize,
    reg: u8,
) -> Option<u32> {
    resolve_pgo_call_hint(ctx, pc, len).or_else(|| resolve_call_hint(ctx, inst_idx, reg))
}

#[allow(clippy::too_many_arguments)]
/// Statically infer a likely unique module-local callee `fn_id` for guarded AOT devirtualization.
pub(super) fn resolve_call_hint(ctx: &EmitCtx<'_>, inst_idx: usize, mut reg: u8) -> Option<u32> {
    // A closure call can be separated from its definition by one store
    // per capture, or by the moves preparing a wide argument list.
    let window = if ctx.fa.meta.num_upvalues != 0 { 32 } else { 16 };
    let start = inst_idx.saturating_sub(window);
    for i in (start..inst_idx).rev() {
        let prev = &ctx.fa.insts[i];
        match prev.op {
            DecodedOp::GetById { dst, atom, .. } | DecodedOp::GetGlobalById { dst, atom, .. } if dst == reg => {
                return ctx
                    .view
                    .string_entry(u32::from(atom))
                    .filter(|se| !se.is_two_byte)
                    .and_then(|se| ctx.hints.unique_fn_by_name.get(se.raw).copied());
            }
            DecodedOp::NewClosure { dst, fn_id, .. } | DecodedOp::NewClosure1 { dst, fn_id, .. } if dst == reg => {
                let id = fn_id as u32;
                return ctx.hints.compiled_fns.contains(&id).then_some(id);
            }
            DecodedOp::GetUpval { dst, idx } if dst == reg => {
                return ctx.hints.upval_fn_hints.get(&(ctx.fa.fn_id, idx)).copied();
            }
            DecodedOp::GetUpvals { dst, start, count }
                if reg >= dst && (reg as usize) < (dst as usize) + (count as usize) =>
            {
                return ctx
                    .hints
                    .upval_fn_hints
                    .get(&(ctx.fa.fn_id, start.wrapping_add(reg - dst)))
                    .copied();
            }
            DecodedOp::LoadCell { dst, cell } if dst == reg => reg = cell,
            DecodedOp::GetByIdx { dst, obj, idx: 0 } if dst == reg => reg = obj,
            DecodedOp::GetByVal { dst, obj, key } if dst == reg => {
                if i > 0 && matches!(ctx.fa.insts[i - 1].op, DecodedOp::LoadZero(z) if z == key) {
                    reg = obj;
                    continue;
                }
                return None;
            }
            DecodedOp::Mov { dst, src } if dst == reg => reg = src,
            op => {
                let (_, defs) = crate::analyze::op_use_def(op, ctx.fa.meta.num_regs);
                if defs.contains(reg) {
                    return None;
                }
            }
        }
        if ctx.fa.label_pcs.contains(&prev.pc) {
            break;
        }
    }
    // A control-flow join can hide the original GetUpvals. This is only
    // a prediction. Dispatch still checks the module, id and native entry.
    if let DecodedOp::GetUpvals { dst, start, count } = ctx.fa.insts.first()?.op
        && let Some(offset) = reg.checked_sub(dst).filter(|&j| j < count)
    {
        return ctx.hints.upval_fn_hints.get(&(ctx.fa.fn_id, start.checked_add(offset)?)).copied();
    }
    None
}

// @ref LLP 0005.006#2-liveness-filtered-safepoint-spills-in-ibex-aot — native retry operands
fn spill_call_regs(out: &mut String, ctx: &EmitCtx<'_>, inst_idx: usize, required: RegSet) {
    // A native call or constructor can pause and retry the same instruction.
    // Save last-use operands before dispatch, while GC has not moved them.
    let retry = ctx.fa.live_in[inst_idx].difference(required);
    if !ctx.frame_backed && !retry.is_empty() {
        out.push_str("if (__builtin_expect(vm->fuel_remaining_u64 != UINT64_MAX, 0)) { ");
        for r in retry.iter() {
            let _ = write!(out, "fp->regs[{r}] = r{r}; ");
        }
        out.push_str("} ");
    }
    ctx.spill_regs(out, required);
}

/// Emit a call site as one `{prefix}_compact_call[_reg]` runtime call. Only the fast paths that
/// avoid work stay inline: a devirtualized leaf known at compile time, and (when registers live in
/// C locals, so a call means spilling them) zero-safepoint native leaves.
///
/// @ref LLP 0007.003#11-pre-spill-zero-safepoint-leaf-helper-ibex_try_call_native_or_cap_fast — pre-spill compact_ics callsite
#[allow(clippy::too_many_arguments)]
fn emit_compact_call_site(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    inst_idx: usize,
    pc: usize,
    len: usize,
    dst: u8,
    callee_expr: &str,
    this_expr: &str,
    arg_exprs: &[String],
    live_after: RegSet,
    hint: Option<u32>,
) {
    let prefix = ctx.prefix;
    let argc = arg_exprs.len();
    let arg = |i: usize| arg_exprs.get(i).map_or("ETAG_UNDEFINED", String::as_str);
    // PGO or named callees win. For anonymous methods, keep at most two
    // guarded leaves per site so large class hierarchies stay compact.
    let candidates = match (hint, ctx.fa.insts[inst_idx].op) {
        (None, DecodedOp::CallProp0 { atom, .. }
            | DecodedOp::CallProp1 { atom, .. }
            | DecodedOp::CallProp2 { atom, .. }) => ctx.hints.method_targets.get(&atom)
            .filter(|ids| ids.len() <= 2).map(Vec::as_slice).unwrap_or_default(),
        _ => hint.as_slice(),
    };
    let mut leaves = candidates.iter()
        .filter(|id| argc <= 3 && ctx.hints.dispatch_leaf_set.contains(*id)).peekable();
    let has_leaf = leaves.peek().is_some();
    let pre_spill = has_leaf || !ctx.frame_backed;
    let _ = writeln!(out, "    {{ uint64_t _cv = {callee_expr}, _tv = {this_expr}, _cret = ETAG_UNDEFINED;");
    if pre_spill {
        let _ = writeln!(out, "      int _fl_hit = 0;");
    }
    if has_leaf {
        let _ = writeln!(out, "      if (__builtin_expect((budget > 1u) & ((_cv & PTAG_MASK) == PTAG_OBJECT), 1)) {{");
        let _ = writeln!(out, "          const uint8_t *_fcl = cage + (uint32_t)_cv; uint64_t _fcw; memcpy(&_fcw, _fcl, 8);");
        let _ = writeln!(out, "          if (__builtin_expect((uint8_t)_fcw == CELL_CLOSURE && vm->aot_depth < IBEX_AOT_MAX_DEPTH && fp + 1 < vm->frames_end && (size_t)(vm->reg_stack_end - (fp->regs + fp->num_regs)) >= 24u, 1)) {{");
        let _ = writeln!(out, "              uint32_t _fcm; memcpy(&_fcm, _fcl + 20, 4);");
        for lid in leaves {
            let _ = writeln!(out, "              if ((uint32_t)(_fcw >> 32) == {lid}u && _fcm == vm->cur_module_id && vm->funcs[{lid}u].aot_fn == {prefix}_fn_{lid})");
            let _ = writeln!(out, "                  _fl_hit = {prefix}_fast_leaf_{lid}(vm, cage, (uint32_t)_cv, vm->funcs[{lid}u].ics, _tv, {}, {}, {}, &_cret);", arg(0), arg(1), arg(2));
        }
        let _ = write!(out, "              if (__builtin_expect(_fl_hit, 1)) {{ --budget;");
        emit_dv_invalidate(out, &ctx.dv_plan, inst_idx);
        emit_glicm_invalidate(out, &ctx.glicm_plan, inst_idx);
        emit_ta_invalidate(out, &ctx.ta_plan, inst_idx);
        let _ = writeln!(out, " }}\n          }}\n      }}");
    }
    if !ctx.frame_backed {
        let _ = write!(out, "      if (!_fl_hit && (_cv & PTAG_MASK) == PTAG_OBJECT && cage[(uint32_t)_cv] == CELL_NATIVE_FN) {{ ");
        // @ref LLP 0007.006#1-aot-inline-leaf-calls-monomorphic-getbyid-and-ctz-dead-register-clearing — arity-specialized inline CapFast/Math leaf in loops
        if !ctx.use_ool_helpers && ctx.fa.has_loops && argc > 0 {
            let _ = write!(out, "_fl_hit = ibex_aot_call_leaf_{argc}(vm, cage, _cv, _tv, {}, &_cret);", arg_exprs.join(", "));
        } else if argc > 0 {
            let _ = write!(out, "uint64_t _na[{argc}] = {{ {} }}; _fl_hit = ibex_try_call_native_or_cap_fast(vm, cage, _cv, _tv, _na, {argc}u, &_cret);", arg_exprs.join(", "));
        } else {
            let _ = write!(out, "_fl_hit = ibex_try_call_native_or_cap_fast(vm, cage, _cv, _tv, NULL, 0u, &_cret);");
        }
        let _ = writeln!(out, " }}");
    }
    if pre_spill {
        let _ = write!(out, "      if (__builtin_expect(!_fl_hit, {})) ", u8::from(!has_leaf));
    } else {
        out.push_str("      ");
    }
    out.push_str("{ ");
    spill_call_regs(out, ctx, inst_idx, live_after);
    let site = call_site(pc, len, dst, argc);
    let skip_leaf_wrap = hint.is_some() && !has_leaf;
    if argc <= 2 {
        // live_after is the spill set and excludes the new definition even
        // when used. Only the normal successor can prove the result dead.
        let unused = argc > 0 && !has_leaf && ctx.fa.live_in.get(inst_idx + 1)
            .is_some_and(|next| !next.contains(dst));
        let helper = if unused {
            "ibex_aot_compact_call_reg_unused".to_owned()
        } else if skip_leaf_wrap {
            "ibex_aot_compact_call_reg_noleaf".to_owned()
        } else {
            format!("{prefix}_compact_call_reg")
        };
        let _ = write!(out, " int32_t _cst = {helper}(vm, fp, _cv, _tv, {}, {}, {site}, &_cret); ", arg(0), arg(1));
    } else {
        let callee_fn = if skip_leaf_wrap {
            "ibex_aot_compact_call_noleaf".to_string()
        } else {
            format!("{prefix}_compact_call")
        };
        let _ = write!(out, " uint64_t _ca[{argc}] = {{ {} }}; int32_t _cst = {callee_fn}(vm, fp, _cv, _tv, _ca, {site}, &_cret); ", arg_exprs.join(", "));
    }
    ctx.check_call(out, inst_idx, pc, live_after);
    let _ = writeln!(out, " }} r{dst} = _cret; }}");
}

#[allow(clippy::too_many_arguments)]
pub(super) fn emit_call(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    inst_idx: usize,
    pc: usize,
    len: usize,
    dst: u8,
    base: u8,
    argc: u8,
    live_in: RegSet,
    live_after: RegSet,
) {
    let prefix = ctx.prefix;
    let fast_leaves = ctx.fast_leaves;
    let post_pc = pc + len;
    let this_r = base + 1;
    let hint = resolve_call_hint_with_pgo(ctx, inst_idx, pc, len, base);
    if ctx.compact_calls && argc <= 4 {
        let arg_exprs: Vec<String> = (0..argc)
            .map(|i| format!("r{}", (base as usize) + 2 + (i as usize)))
            .collect();
        emit_compact_call_site(
            out,
            ctx,
            inst_idx,
            pc,
            len,
            dst,
            &format!("r{base}"),
            &format!("r{this_r}"),
            &arg_exprs,
            live_after,
            hint,
        );
        return;
    }
    let _ = writeln!(out, "    {{ int _called = 0; uint64_t _cv = r{base};");
    let _ = writeln!(out, "      if (__builtin_expect((_cv & PTAG_MASK) == PTAG_OBJECT, 1)) {{");
    let _ = writeln!(out, "          uint8_t *_cl = cage + (uint32_t)_cv; uint64_t _cw0; memcpy(&_cw0, _cl, 8);");
    let _ = writeln!(out, "          if (__builtin_expect(((uint32_t)_cw0 & 0xffu) == CELL_CLOSURE, 1)) {{");
    let _ = writeln!(out, "              uint32_t _cl_mod; memcpy(&_cl_mod, _cl + 20, 4);");
    let _ = writeln!(out, "              if (__builtin_expect(_cl_mod == vm->cur_module_id, 1)) {{");
    let _ = writeln!(out, "              uint32_t _cfid = (uint32_t)(_cw0 >> 32);");
    let word_call = crate::loop_opt_multi::word_call::emit(out, ctx, argc, base, dst);
    let hint_leaf = hint.filter(|id| ctx.hints.dispatch_leaf_set.contains(id));
    let hint_is_non_leaf = hint.is_some() && hint_leaf.is_none();
    let use_inline_fl = !hint_is_non_leaf
        && !fast_leaves.is_empty()
        && fast_leaves.len() <= 2
        && argc <= 3;
    let use_dispatch_fl = !hint_is_non_leaf && !use_inline_fl && ctx.has_dispatch_leaves && argc <= 3;
    if (hint_leaf.is_some() && argc <= 3) || use_inline_fl || use_dispatch_fl {
        let a0 = if argc >= 1 { format!("r{}", base + 2) } else { "ETAG_UNDEFINED".to_owned() };
        let a1 = if argc >= 2 { format!("r{}", base + 3) } else { "ETAG_UNDEFINED".to_owned() };
        let a2 = if argc >= 3 { format!("r{}", base + 4) } else { "ETAG_UNDEFINED".to_owned() };
        let _ = writeln!(out, "              if (__builtin_expect((budget > 1u) & (vm->aot_depth < IBEX_AOT_MAX_DEPTH) & (fp + 1 < vm->frames_end) & ((size_t)(vm->reg_stack_end - (fp->regs + fp->num_regs)) >= 24u), 1)) {{");
        let _ = writeln!(out, "                  uint64_t _fl_ret = ETAG_UNDEFINED;");
        if let Some(lid) = hint_leaf {
            let _ = writeln!(out, "                  if (__builtin_expect(_cfid == {lid}u && vm->funcs[{lid}u].aot_fn == {prefix}_fn_{lid} && {prefix}_fast_leaf_{lid}(vm, cage, (uint32_t)_cv, vm->funcs[{lid}u].ics, r{this_r}, {a0}, {a1}, {a2}, &_fl_ret), 1)) {{ --budget; r{dst} = _fl_ret; _called = 1; }}");
        } else if use_inline_fl {
            let _ = writeln!(out, "                  switch (_cfid) {{");
            for &lid in fast_leaves {
                let _ = writeln!(
                    out,
                    "                      case {lid}u: {{ FuncExecMeta *_lfm = &vm->funcs[{lid}u]; if (__builtin_expect(_lfm->aot_fn == {prefix}_fn_{lid} && {prefix}_fast_leaf_{lid}(vm, cage, (uint32_t)_cv, _lfm->ics, r{this_r}, {a0}, {a1}, {a2}, &_fl_ret), 1)) {{ --budget; r{dst} = _fl_ret; _called = 1; }} }} break;"
                );
            }
            let _ = writeln!(out, "                      default: break;");
            let _ = writeln!(out, "                  }}");
        } else {
            let _ = writeln!(out, "                  if (__builtin_expect({prefix}_IS_LEAF(_cfid), 0) && {prefix}_dispatch_fast_leaf(vm, cage, _cfid, (uint32_t)_cv, r{this_r}, {a0}, {a1}, {a2}, &_fl_ret)) {{ --budget; r{dst} = _fl_ret; _called = 1; }}");
        }
        let _ = writeln!(out, "              }}");
        let _ = writeln!(out, "              if (__builtin_expect(!_called, 0)) {{");
    }
    let _ = writeln!(out, "              FuncExecMeta *_cfm = &vm->funcs[_cfid];");
    let _ = writeln!(out, "              if (__builtin_expect((_cfm->flags & FUNC_FLAG_CLASS_CTOR) == 0u, 1)) {{");
    let _ = writeln!(out, "              if (__builtin_expect(_cfm->code == NULL, 0)) {{");
    let _ = writeln!(out, "                  vm->fp = fp; vm->cur_ip = fm->code + {pc}u;");
    let _ = writeln!(out, "                  const uint8_t *_vc = ibex_slow_verify_fn(vm, _cfid);");
    let _ = writeln!(out, "                  if (!_vc) {{ SAVE_BUDGET(); return vm->status; }}");
    let _ = writeln!(out, "                  _cfm = &vm->funcs[_cfid];");
    let _ = writeln!(out, "              }}");
    let _ = writeln!(out, "              CallFrame *_nxt = fp + 1; uint64_t *_nr = fp->regs + fp->num_regs; uint16_t _nregs = _cfm->num_regs;");
    let _ = writeln!(out, "              uint16_t _fregs = {argc}u > (uint32_t)_nregs ? (uint16_t){argc}u : _nregs;");
    let _ = writeln!(out, "              if (__builtin_expect(_nxt >= vm->frames_end || (size_t)(vm->reg_stack_end - _nr) < (size_t)_fregs || vm->aot_depth >= IBEX_AOT_MAX_DEPTH, 0)) {{");
    let _ = write!(out, "                  ");
    ctx.spill(out, live_after, pc);
    let _ = writeln!(out, " SAVE_BUDGET(); (void)ibex_slow_stack_overflow(vm); AOT_THROW_AT({pc}u);");
    let _ = writeln!(out, "              }}");
    let _ = write!(out, "              ");
    // Copy short argument lists directly from C locals. The callee roots
    // them before any safepoint. Larger lists use the caller register file.
    // @ref LLP 0005.006#2-liveness-filtered-safepoint-spills-in-ibex-aot — spill only values live after the call
    let direct_args = argc <= 8 || (!ctx.frame_backed && argc <= 16);
    ctx.spill(out, if direct_args { live_after } else { live_in }, pc);
    out.push('\n');
    if direct_args {
        for i in 0..argc {
            let arg_r = base + 2 + i;
            let _ = writeln!(out, "              _nr[{i}u] = r{arg_r};");
        }
        let _ = writeln!(out, "              if ({argc}u < (uint32_t)_nregs) {prefix}_fill_undef(_nr, {argc}u, _nregs);");
    } else {
        let _ = writeln!(out, "              for (uint32_t _i = 0; _i < {argc}u; _i++) _nr[_i] = fp->regs[{base}u + 2u + _i];");
        let _ = writeln!(out, "              if ({argc}u < (uint32_t)_nregs) {prefix}_fill_undef(_nr, {argc}u, _nregs);");
    }
    let _ = writeln!(out, "              _nxt->saved_ip = fm->code + {post_pc}u; _nxt->saved_regs = fp->regs; _nxt->saved_ics = fm->ics;");
    let _ = writeln!(out, "              _nxt->regs = _nr; _nxt->closure = _cv; _nxt->this_val = r{this_r};");
    if (ctx.frame_backed || !direct_args) && live_in != live_after {
        let _ = write!(out, "              ");
        emit_clear_dead(out, "fp->regs", ctx.fa.meta.num_regs as usize, live_after, ctx.prefix);
        out.push('\n');
    }
    let _ = writeln!(out, "              uint64_t _fmeta = (uint64_t)_cfid | ((uint64_t)_fregs << 32) | ((uint64_t){dst}u << 48);");
    let _ = writeln!(out, "              memcpy(&_nxt->fn_id, &_fmeta, 8); _nxt->argc = {argc}u; _nxt->mod_id = vm->cur_module_id;");
    let _ = writeln!(out, "              if (__builtin_expect(--budget == 0u, 0)) {{");
    let _ = writeln!(out, "                  vm->fp = _nxt; vm->cur_ip = _cfm->code;");
    let _ = writeln!(out, "                  budget = ibex_slow_budget(vm);");
    let _ = writeln!(out, "                  if (__builtin_expect(budget == 0u, 0)) {{");
    let _ = writeln!(out, "                      vm->paused_regs = _nr; vm->paused_ics = _cfm->ics; vm->fuel_budget_left = 0u; return DISPATCH_BUDGET;");
    let _ = writeln!(out, "                  }}");
    let _ = writeln!(out, "              }}");
    let _ = writeln!(out, "              vm->fp = _nxt; vm->fuel_budget_left = budget;");
    let _ = writeln!(out, "              uint64_t _cret = ETAG_UNDEFINED; int32_t _cst;");
    if let Some(kid) = hint {
        let _ = writeln!(out, "              if (__builtin_expect(_cfid == {kid}u && _cfm->aot_fn == {prefix}_fn_{kid}, 1)) {{ vm->aot_depth++; _cst = {prefix}_fn_{kid}(vm, _nxt, &_cret); vm->aot_depth--; }}");
        let _ = writeln!(out, "              else if (__builtin_expect(_cfm->aot_fn != NULL, 1)) {{ vm->aot_depth++; _cst = _cfm->aot_fn(vm, _nxt, &_cret); vm->aot_depth--; }}");
    } else {
        let _ = writeln!(out, "              if (__builtin_expect(_cfm->aot_fn != NULL, 1)) {{ vm->aot_depth++; _cst = _cfm->aot_fn(vm, _nxt, &_cret); vm->aot_depth--; }}");
    }
    let _ = writeln!(out, "              else {{ _cst = ibex_aot_dispatch_interpreted(vm, _nxt, _cfid, &_cret); }}");
    let _ = writeln!(out, "              if (__builtin_expect(_cst == DISPATCH_BUDGET, 0)) return DISPATCH_BUDGET;");
    let _ = writeln!(out, "              budget = vm->fuel_budget_left; vm->fp = fp;");
    let _ = writeln!(out, "              if (__builtin_expect(_cst != DISPATCH_OK, 0)) AOT_EXIT(_cst, {pc}u);");
    let _ = write!(out, "              ");
    ctx.reload(out, live_after);
    out.push('\n');
    let _ = writeln!(out, "              r{dst} = _cret; _called = 1;");
    let _ = writeln!(out, "              }}");
    if word_call || (hint_leaf.is_some() && argc <= 3) || use_inline_fl || use_dispatch_fl {
        let _ = writeln!(out, "              }}");
    }
    emit_dv_invalidate(out, &ctx.dv_plan, inst_idx);
    emit_glicm_invalidate(out, &ctx.glicm_plan, inst_idx);
    emit_ta_invalidate(out, &ctx.ta_plan, inst_idx);
    let _ = writeln!(out, "              }}");
    if argc <= 4 {
        let _ = writeln!(out, "          }} else if (((uint32_t)_cw0 & 0xffu) == CELL_NATIVE_FN) {{");
        let _ = writeln!(out, "              uint32_t _nbid = (uint32_t)(_cw0 >> 32); uint64_t _nret = ETAG_UNDEFINED;");
        let arg_ptr = if argc == 0 {
            "NULL"
        } else {
            let nvals: Vec<String> = (0..argc).map(|i| format!("r{}", (base as usize) + 2 + (i as usize))).collect();
            let _ = writeln!(out, "              uint64_t _na[{argc}] = {{ {} }};", nvals.join(", "));
            "_na"
        };
        let _ = writeln!(out, "              if (_nbid == 7u) {{ if (ibex_try_call_cap_fast(vm, _cl, _cw0, {arg_ptr}, {argc}u, &_nret)) {{ r{dst} = _nret; _called = 1; }} }}");
        if argc == 2 {
            let _ = writeln!(out, "              else if (_nbid == BID_MATH_IMUL && (_na[0] < FIRST_TAG_BITS) & (_na[1] < FIRST_TAG_BITS)) {{ double _im = (double)(int32_t)((uint32_t)js_to_i32(u64_to_f64(_na[0])) * (uint32_t)js_to_i32(u64_to_f64(_na[1]))); uint64_t _iu; memcpy(&_iu, &_im, 8); r{dst} = _iu; _called = 1; }}");
        }
        let _ = writeln!(out, "              else if ((_nbid >= 424u && _nbid <= 431u) || (_nbid >= 434u && _nbid <= 441u)) {{ if (ibex_try_call_dataview_fast(vm, cage, _nbid, r{this_r}, {arg_ptr}, {argc}u, &_nret)) {{ r{dst} = _nret; _called = 1; }} }}");
        if argc <= 3 {
            let _ = writeln!(out, "              else if (_nbid != 459u) {{ if (ibex_try_call_native_fast(vm, cage, _nbid, r{this_r}, {arg_ptr}, {argc}u, &_nret)) {{ r{dst} = _nret; _called = 1; }} }}");
        }
    }
    let _ = writeln!(out, "          }}");
    let _ = writeln!(out, "      }}");
    let _ = writeln!(out, "      if (__builtin_expect(!_called, 0)) {{");
    let _ = write!(out, "          ");
    ctx.spill(out, live_in, pc);
    let _ = writeln!(out, " SAVE_BUDGET();");
    let _ = writeln!(out, "          uint64_t _cret = ibex_aot_call_native_or_hof(vm, _cv, fp->regs[{this_r}u], &fp->regs[{base}u + 2u], {argc}u);");
    let _ = write!(out, "          budget = vm->fuel_budget_left; ");
    ctx.check_slow(out, inst_idx, pc, live_after);
    let _ = writeln!(out, " r{dst} = _cret;");
    let _ = writeln!(out, "      }} }}");
}
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_direct_call(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    inst_idx: usize,
    pc: usize,
    len: usize,
    dst: u8,
    callee_expr: &str,
    this_expr: &str,
    args: &[u8],
    live_in: RegSet,
    live_after: RegSet,
    hint: Option<u32>,
) {
    let prefix = ctx.prefix;
    let fast_leaves = ctx.fast_leaves;
    let post_pc = pc + len;
    let argc = args.len();
    let factory = crate::scalar_object::factory_call(ctx, inst_idx, dst, args);
    if factory.is_some() || (ctx.compact_calls && argc <= 4 && !(hint.is_some() && recursive_builder(ctx))) {
        let arg_exprs: Vec<String> = args.iter().map(|r| format!("r{r}")).collect();
        let inline = factory.or_else(|| method_wrapper::at_site(ctx, inst_idx, dst, args));
        if let Some(code) = &inline {
            out.push_str("    { int _wrapped = 0;\n");
            if matches!(ctx.fa.insts[inst_idx].op, DecodedOp::CallThis1 { .. } | DecodedOp::CallThis2 { .. }) {
                let _ = writeln!(out, "      uint64_t _cp_cv = {callee_expr}, _cp_ov = {this_expr};");
            }
            out.push_str(code);
            out.push_str("      if (_wrapped) {");
            emit_dv_invalidate(out, &ctx.dv_plan, inst_idx);
            emit_glicm_invalidate(out, &ctx.glicm_plan, inst_idx);
            emit_ta_invalidate(out, &ctx.ta_plan, inst_idx);
            out.push_str(" } else {\n");
        }
        emit_compact_call_site(
            out,
            ctx,
            inst_idx,
            pc,
            len,
            dst,
            callee_expr,
            this_expr,
            &arg_exprs,
            live_after,
            hint,
        );
        if inline.is_some() { out.push_str("      } }\n"); }
        return;
    }
    let _ = writeln!(out, "    {{ int _called = 0; uint64_t _cv = {callee_expr}, _tv = {this_expr};");
    let _ = writeln!(out, "      if (__builtin_expect((_cv & PTAG_MASK) == PTAG_OBJECT, 1)) {{");
    let _ = writeln!(out, "          uint8_t *_cl = cage + (uint32_t)_cv; uint64_t _cw0; memcpy(&_cw0, _cl, 8);");
    let _ = writeln!(out, "          if (__builtin_expect(((uint32_t)_cw0 & 0xffu) == CELL_CLOSURE, 1)) {{");
    let _ = writeln!(out, "              uint32_t _cl_mod; memcpy(&_cl_mod, _cl + 20, 4);");
    let _ = writeln!(out, "              if (__builtin_expect(_cl_mod == vm->cur_module_id, 1)) {{");
    let _ = writeln!(out, "              uint32_t _cfid = (uint32_t)(_cw0 >> 32);");
    let hint_leaf = hint.filter(|id| ctx.hints.dispatch_leaf_set.contains(id));
    let hint_trav = if argc == 1 && !ctx.frame_backed {
        hint.and_then(|id| ctx.hints.fast_traversals.get(&id).map(|&sp| (id, sp)))
    } else {
        None
    };
    let hint_is_non_leaf = hint.is_some() && hint_leaf.is_none();
    let use_inline_fl = !hint_is_non_leaf && !fast_leaves.is_empty() && fast_leaves.len() <= 2;
    let use_dispatch_fl = !hint_is_non_leaf && !use_inline_fl && ctx.has_dispatch_leaves;
    let has_fast_call = hint_trav.is_some() || hint_leaf.is_some() || use_inline_fl || use_dispatch_fl;
    if let Some((tid, tspace)) = hint_trav {
        let a0 = format!("r{}", args[0]);
        let call_len = post_pc - pc;
        let _ = writeln!(out, "              if (__builtin_expect(_cfid == {tid}u && vm->funcs[{tid}u].aot_fn == {prefix}_fn_{tid} && (fp + 1 < vm->frames_end) & ((size_t)(vm->reg_stack_end - (fp->regs + fp->num_regs)) >= {tspace}u) & (vm->aot_depth < IBEX_AOT_MAX_DEPTH), 1)) {{");
        let _ = writeln!(out, "                  int _fe = {prefix}_fe_{tid}(vm, cage, _tv, {a0}, &budget);");
        let _ = writeln!(out, "                  if (__builtin_expect(_fe == 1, 1)) {{ r{dst} = ETAG_UNDEFINED; _called = 1; }}");
        let _ = writeln!(out, "                  else if (__builtin_expect(_fe == 2, 0)) {{");
        let _ = write!(out, "                      ");
        ctx.spill(out, live_after, pc);
        out.push('\n');
        let _ = writeln!(out, "                      uint64_t _cret = ETAG_UNDEFINED;");
        let _ = writeln!(out, "                      int32_t _cst = {prefix}_fe_resume_{tid}(vm, fp, _cv, _tv, fm->code + {post_pc}u, {dst}u, {call_len}u, &_cret);");
        let _ = writeln!(out, "                      if (__builtin_expect(_cst == DISPATCH_BUDGET, 0)) return DISPATCH_BUDGET;");
        let _ = writeln!(out, "                      budget = vm->fuel_budget_left; vm->fp = fp;");
        let _ = writeln!(out, "                      if (__builtin_expect(_cst != DISPATCH_OK, 0)) AOT_EXIT(_cst, {pc}u);");
        let _ = write!(out, "                      ");
        ctx.reload(out, live_after);
        out.push('\n');
        let _ = writeln!(out, "                      r{dst} = _cret; _called = 1;");
        let _ = writeln!(out, "                  }}");
        let _ = writeln!(out, "              }}");
        let _ = writeln!(out, "              if (__builtin_expect(!_called, 0)) {{");
    } else if hint_leaf.is_some() || use_inline_fl || use_dispatch_fl {
        let a0 = args.first().map(|r| format!("r{r}")).unwrap_or_else(|| "ETAG_UNDEFINED".to_owned());
        let a1 = args.get(1).map(|r| format!("r{r}")).unwrap_or_else(|| "ETAG_UNDEFINED".to_owned());
        let a2 = args.get(2).map(|r| format!("r{r}")).unwrap_or_else(|| "ETAG_UNDEFINED".to_owned());
        let _ = writeln!(out, "              if (__builtin_expect((budget > 1u) & (vm->aot_depth < IBEX_AOT_MAX_DEPTH) & (fp + 1 < vm->frames_end) & ((size_t)(vm->reg_stack_end - (fp->regs + fp->num_regs)) >= 24u), 1)) {{");
        let _ = writeln!(out, "                  uint64_t _fl_ret = ETAG_UNDEFINED;");
        if let Some(lid) = hint_leaf {
            let _ = writeln!(out, "                  if (__builtin_expect(_cfid == {lid}u && vm->funcs[{lid}u].aot_fn == {prefix}_fn_{lid} && {prefix}_fast_leaf_{lid}(vm, cage, (uint32_t)_cv, vm->funcs[{lid}u].ics, _tv, {a0}, {a1}, {a2}, &_fl_ret), 1)) {{ --budget; r{dst} = _fl_ret; _called = 1; }}");
        } else if use_inline_fl {
            let _ = writeln!(out, "                  switch (_cfid) {{");
            for &lid in fast_leaves {
                let _ = writeln!(
                    out,
                    "                      case {lid}u: {{ FuncExecMeta *_lfm = &vm->funcs[{lid}u]; if (__builtin_expect(_lfm->aot_fn == {prefix}_fn_{lid} && {prefix}_fast_leaf_{lid}(vm, cage, (uint32_t)_cv, _lfm->ics, _tv, {a0}, {a1}, {a2}, &_fl_ret), 1)) {{ --budget; r{dst} = _fl_ret; _called = 1; }} }} break;"
                );
            }
            let _ = writeln!(out, "                      default: break;");
            let _ = writeln!(out, "                  }}");
        } else {
            let _ = writeln!(out, "                  if (__builtin_expect({prefix}_IS_LEAF(_cfid), 0) && {prefix}_dispatch_fast_leaf(vm, cage, _cfid, (uint32_t)_cv, _tv, {a0}, {a1}, {a2}, &_fl_ret)) {{ --budget; r{dst} = _fl_ret; _called = 1; }}");
        }
        let _ = writeln!(out, "              }}");
        let _ = writeln!(out, "              if (__builtin_expect(!_called, 0)) {{");
    }
    let _ = writeln!(out, "              FuncExecMeta *_cfm = &vm->funcs[_cfid];");
    let _ = writeln!(out, "              if (__builtin_expect((_cfm->flags & FUNC_FLAG_CLASS_CTOR) == 0u, 1)) {{");
    let _ = writeln!(out, "              if (__builtin_expect(_cfm->code == NULL, 0)) {{");
    let _ = writeln!(out, "                  vm->fp = fp; vm->cur_ip = fm->code + {pc}u;");
    let _ = writeln!(out, "                  const uint8_t *_vc = ibex_slow_verify_fn(vm, _cfid);");
    let _ = writeln!(out, "                  if (!_vc) {{ SAVE_BUDGET(); return vm->status; }}");
    let _ = writeln!(out, "                  _cfm = &vm->funcs[_cfid];");
    let _ = writeln!(out, "              }}");
    let _ = writeln!(out, "              CallFrame *_nxt = fp + 1; uint64_t *_nr = fp->regs + fp->num_regs; uint16_t _nregs = _cfm->num_regs;");
    let _ = writeln!(out, "              uint16_t _fregs = {argc}u > (uint32_t)_nregs ? (uint16_t){argc}u : _nregs;");
    let _ = writeln!(out, "              if (__builtin_expect(_nxt >= vm->frames_end || (size_t)(vm->reg_stack_end - _nr) < (size_t)_fregs || vm->aot_depth >= IBEX_AOT_MAX_DEPTH, 0)) {{");
    let _ = write!(out, "                  ");
    ctx.spill(out, live_after, pc);
    let _ = writeln!(out, " SAVE_BUDGET(); (void)ibex_slow_stack_overflow(vm); AOT_THROW_AT({pc}u);");
    let _ = writeln!(out, "              }}");
    let base_case = hint.and_then(|id| null_base_case(ctx, id, args, dst));
    if let Some(code) = &base_case {
        out.push_str(code);
    }
    let _ = write!(out, "              ");
    ctx.spill(out, live_after, pc);
    out.push('\n');
    for (i, &ar) in args.iter().enumerate() {
        let _ = writeln!(out, "              _nr[{i}u] = r{ar};");
    }
    let _ = writeln!(out, "              if ({argc}u < (uint32_t)_nregs) {prefix}_fill_undef(_nr, {argc}u, _nregs);");
    let _ = writeln!(out, "              _nxt->saved_ip = fm->code + {post_pc}u; _nxt->saved_regs = fp->regs; _nxt->saved_ics = fm->ics;");
    let _ = writeln!(out, "              _nxt->regs = _nr; _nxt->closure = _cv; _nxt->this_val = _tv;");
    if ctx.frame_backed && live_in != live_after {
        let _ = write!(out, "              ");
        emit_clear_dead(out, "fp->regs", ctx.fa.meta.num_regs as usize, live_after, ctx.prefix);
        out.push('\n');
    }
    let _ = writeln!(out, "              uint64_t _fmeta = (uint64_t)_cfid | ((uint64_t)_fregs << 32) | ((uint64_t){dst}u << 48);");
    let _ = writeln!(out, "              memcpy(&_nxt->fn_id, &_fmeta, 8); _nxt->argc = {argc}u; _nxt->mod_id = vm->cur_module_id;");
    let _ = writeln!(out, "              if (__builtin_expect(--budget == 0u, 0)) {{");
    let _ = writeln!(out, "                  vm->fp = _nxt; vm->cur_ip = _cfm->code;");
    let _ = writeln!(out, "                  budget = ibex_slow_budget(vm);");
    let _ = writeln!(out, "                  if (__builtin_expect(budget == 0u, 0)) {{");
    let _ = writeln!(out, "                      vm->paused_regs = _nr; vm->paused_ics = _cfm->ics; vm->fuel_budget_left = 0u; return DISPATCH_BUDGET;");
    let _ = writeln!(out, "                  }}");
    let _ = writeln!(out, "              }}");
    let _ = writeln!(out, "              vm->fp = _nxt; vm->fuel_budget_left = budget;");
    let _ = writeln!(out, "              uint64_t _cret = ETAG_UNDEFINED; int32_t _cst;");
    if let Some(kid) = hint {
        let _ = writeln!(out, "              if (__builtin_expect(_cfid == {kid}u && _cfm->aot_fn == {prefix}_fn_{kid}, 1)) {{ vm->aot_depth++; _cst = {prefix}_fn_{kid}(vm, _nxt, &_cret); vm->aot_depth--; }}");
        let _ = writeln!(out, "              else if (__builtin_expect(_cfm->aot_fn != NULL, 1)) {{ vm->aot_depth++; _cst = _cfm->aot_fn(vm, _nxt, &_cret); vm->aot_depth--; }}");
    } else {
        let _ = writeln!(out, "              if (__builtin_expect(_cfm->aot_fn != NULL, 1)) {{ vm->aot_depth++; _cst = _cfm->aot_fn(vm, _nxt, &_cret); vm->aot_depth--; }}");
    }
    let _ = writeln!(out, "              else {{ _cst = ibex_aot_dispatch_interpreted(vm, _nxt, _cfid, &_cret); }}");
    let _ = writeln!(out, "              if (__builtin_expect(_cst == DISPATCH_BUDGET, 0)) return DISPATCH_BUDGET;");
    let _ = writeln!(out, "              budget = vm->fuel_budget_left; vm->fp = fp;");
    let _ = writeln!(out, "              if (__builtin_expect(_cst != DISPATCH_OK, 0)) AOT_EXIT(_cst, {pc}u);");
    let _ = write!(out, "              ");
    ctx.reload(out, live_after);
    out.push('\n');
    let _ = writeln!(out, "              r{dst} = _cret; _called = 1;");
    if base_case.is_some() {
        out.push_str("              }\n");
    }
    let _ = writeln!(out, "              }}");
    if has_fast_call {
        let _ = writeln!(out, "              }}");
    }
    emit_dv_invalidate(out, &ctx.dv_plan, inst_idx);
    emit_glicm_invalidate(out, &ctx.glicm_plan, inst_idx);
    emit_ta_invalidate(out, &ctx.ta_plan, inst_idx);
    let _ = writeln!(out, "              }}");
    if argc <= 4 {
        let _ = writeln!(out, "          }} else if (((uint32_t)_cw0 & 0xffu) == CELL_NATIVE_FN) {{");
        let _ = writeln!(out, "              uint32_t _nbid = (uint32_t)(_cw0 >> 32); uint64_t _nret = ETAG_UNDEFINED;");
        let arg_ptr = if argc == 0 {
            "NULL"
        } else {
            let nvals: Vec<String> = args.iter().map(|r| format!("r{r}")).collect();
            let _ = writeln!(out, "              uint64_t _na[{argc}] = {{ {} }};", nvals.join(", "));
            "_na"
        };
        let _ = writeln!(out, "              if (_nbid == 7u) {{ if (ibex_try_call_cap_fast(vm, _cl, _cw0, {arg_ptr}, {argc}u, &_nret)) {{ r{dst} = _nret; _called = 1; }} }}");
        if argc == 2 {
            let _ = writeln!(out, "              else if (_nbid == BID_MATH_IMUL && (_na[0] < FIRST_TAG_BITS) & (_na[1] < FIRST_TAG_BITS)) {{ double _im = (double)(int32_t)((uint32_t)js_to_i32(u64_to_f64(_na[0])) * (uint32_t)js_to_i32(u64_to_f64(_na[1]))); uint64_t _iu; memcpy(&_iu, &_im, 8); r{dst} = _iu; _called = 1; }}");
        }
        let _ = writeln!(out, "              else if ((_nbid >= 424u && _nbid <= 431u) || (_nbid >= 434u && _nbid <= 441u)) {{ if (ibex_try_call_dataview_fast(vm, cage, _nbid, _tv, {arg_ptr}, {argc}u, &_nret)) {{ r{dst} = _nret; _called = 1; }} }}");
        if argc <= 3 {
            let _ = writeln!(out, "              else if (_nbid != 459u) {{ if (ibex_try_call_native_fast(vm, cage, _nbid, _tv, {arg_ptr}, {argc}u, &_nret)) {{ r{dst} = _nret; _called = 1; }} }}");
        }
    }
    let _ = writeln!(out, "          }}");
    let _ = writeln!(out, "      }}");
    let _ = writeln!(out, "      if (__builtin_expect(!_called, 0)) {{");
    let _ = write!(out, "          ");
    ctx.spill(out, live_in, pc);
    let _ = writeln!(out, " SAVE_BUDGET();");
    if argc == 0 {
        let _ = writeln!(out, "          uint64_t _cret = ibex_aot_call_native_or_hof(vm, _cv, _tv, NULL, 0u);");
    } else {
        let vals: Vec<String> = args.iter().map(|r| format!("r{r}")).collect();
        let _ = writeln!(out, "          uint64_t _ab[{argc}] = {{ {} }};", vals.join(", "));
        let _ = writeln!(out, "          uint64_t _cret = ibex_aot_call_native_or_hof(vm, _cv, _tv, _ab, {argc}u);");
    }
    let _ = write!(out, "          budget = vm->fuel_budget_left; ");
    ctx.check_slow(out, inst_idx, pc, live_after);
    let _ = writeln!(out, " r{dst} = _cret;");
    let _ = writeln!(out, "      }} }}");
}

/// Resolve a PGO or static monomorphic constructor `fn_id` for guarded `Construct` devirtualization.
fn resolve_ctor_hint_with_pgo(
    ctx: &EmitCtx<'_>,
    inst_idx: usize,
    pc: usize,
    len: usize,
    mut reg: u8,
) -> Option<u32> {
    const CTOR_HINT_DISQUALIFY: u16 = ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR
        | ibex_bc::FUNC_FLAG_ASYNC
        | ibex_bc::FUNC_FLAG_GENERATOR
        | ibex_bc::FUNC_FLAG_DERIVED_CTOR;
    let is_valid_ctor = |id: u32| {
        ctx.hints.compiled_fns.contains(&id)
            && ctx
                .view
                .function_meta(id)
                .is_some_and(|m| (m.flags & CTOR_HINT_DISQUALIFY) == 0)
    };
    if let Some(cid) = ctx
        .feedback
        .and_then(|fb| fb.mono_callee(ctx.fa.fn_id, pc, len))
        .filter(|&cid| is_valid_ctor(cid))
    {
        return Some(cid);
    }
    // A closure call can be separated from its definition by one store
    // per capture, or by the moves preparing a wide argument list.
    let window = if ctx.fa.meta.num_upvalues != 0 { 32 } else { 16 };
    let start = inst_idx.saturating_sub(window);
    for i in (start..inst_idx).rev() {
        let prev = &ctx.fa.insts[i];
        match prev.op {
            DecodedOp::GetById { dst, atom, .. } | DecodedOp::GetGlobalById { dst, atom, .. } if dst == reg => {
                return ctx
                    .view
                    .string_entry(u32::from(atom))
                    .filter(|se| !se.is_two_byte)
                    .and_then(|se| ctx.hints.unique_ctor_by_name.get(se.raw).copied())
                    .filter(|&id| is_valid_ctor(id));
            }
            DecodedOp::NewClosure { dst, fn_id, .. } | DecodedOp::NewClosure1 { dst, fn_id, .. } if dst == reg => {
                let id = fn_id as u32;
                return is_valid_ctor(id).then_some(id);
            }
            DecodedOp::GetUpval { dst, idx } if dst == reg => {
                return ctx
                    .hints
                    .upval_fn_hints
                    .get(&(ctx.fa.fn_id, idx))
                    .copied()
                    .filter(|&id| is_valid_ctor(id));
            }
            DecodedOp::LoadCell { dst, cell } if dst == reg => reg = cell,
            DecodedOp::Mov { dst, src } if dst == reg => reg = src,
            op => {
                let (_, defs) = crate::analyze::op_use_def(op, ctx.fa.meta.num_regs);
                if defs.contains(reg) {
                    return None;
                }
            }
        }
        if ctx.fa.label_pcs.contains(&prev.pc) {
            break;
        }
    }
    None
}

/// Emit `CallProp0/1/2`: look the callee up, then call it like any other callee. Hot functions find
/// a prototype method inline; large and PGO-cold ones always ask the runtime.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_call_prop(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    inst_idx: usize,
    pc: usize,
    len: usize,
    dst: u8,
    obj: u8,
    atom: u16,
    ic: u8,
    args: &[u8],
    live_in: RegSet,
    live_after: RegSet,
) {
    let argc = args.len();
    let atom_raw = ctx
        .view
        .string_entry(u32::from(atom))
        .filter(|se| !se.is_two_byte)
        .map(|se| se.raw);
    if ctx.view.string_entry(atom.into()).is_some_and(|s| {
        if s.is_two_byte { s.raw == b"f\0i\0l\0l\0" } else { s.raw == b"fill" }
    }) {
        let arg = |i| args.get(i).map_or_else(|| "ETAG_UNDEFINED".to_owned(), |reg| format!("r{reg}"));
        let _ = write!(out, "    if (__builtin_expect(ibex_may_defer_fill_lookup(vm, r{obj}), 0)) {{ ");
        ctx.spill(out, live_in, pc);
        let _ = writeln!(out, " if (ibex_defer_fill_lookup(vm, r{obj}, {}, {}, {argc}u)) return vm->status; }}", arg(0), arg(1));
    }
    let hint = resolve_pgo_call_hint(ctx, pc, len).or_else(|| {
        atom_raw.and_then(|raw| ctx.hints.unique_fn_by_name.get(raw).copied())
    }).or_else(|| {
        let ids = ctx.hints.method_targets.get(&atom)?;
        let mut candidates = ids.iter().copied().filter(|id| {
            ctx.hints.analyses[*id as usize].as_ref().is_some_and(|fa|
                usize::from(fa.meta.num_params) == argc)
        });
        let first = candidates.next()?;
        candidates.next().is_none().then_some(first)
    });
    let fb_cold = matches!(
        ctx.feedback.and_then(|fb| fb.ic_kind(ctx.fa.fn_id, ic)),
        Some(crate::pgo_feedback::IcFeedbackKind::Cold)
    );

    // Inline zero-IC fast path for hot pure `Math.*` calls (`floor`, `ceil`, `trunc`, `abs`,
    // `sqrt`, `clz32`, `imul`, `min`, `max`) avoiding `aot_get_callee` + `ibex_try_call_native_fast`.
    let inline_math: Option<(u32, &'static str)> = match (atom_raw, argc) {
        (Some(b"abs"), 1) => Some((90, "f64_to_u64(fabs(u64_to_f64(_ma0)))")),
        (Some(b"floor"), 1) => Some((91, "f64_to_u64(floor(u64_to_f64(_ma0)))")),
        (Some(b"ceil"), 1) => Some((92, "f64_to_u64(ceil(u64_to_f64(_ma0)))")),
        (Some(b"trunc"), 1) => Some((94, "f64_to_u64(trunc(u64_to_f64(_ma0)))")),
        (Some(b"sqrt"), 1) => Some((97, "f64_to_u64(sqrt(u64_to_f64(_ma0)))")),
        (Some(b"clz32"), 1) => Some((104, "({ uint32_t _cu = (uint32_t)js_to_i32(u64_to_f64(_ma0)); f64_to_u64((double)(_cu == 0u ? 32u : (uint32_t)__builtin_clz(_cu))); })")),
        (Some(b"imul"), 2) => Some((103, "f64_to_u64((double)(int32_t)((uint32_t)js_to_i32(u64_to_f64(_ma0)) * (uint32_t)js_to_i32(u64_to_f64(_ma1))))")),
        (Some(b"min"), 2) => Some((95, "({ double _da = u64_to_f64(_ma0), _db = u64_to_f64(_ma1); (_da != _da || _db != _db) ? CANONICAL_NAN_BITS : (_da == 0.0 && _db == 0.0) ? (_ma0 | _ma1) : (_db < _da ? _ma1 : _ma0); })")),
        (Some(b"max"), 2) => Some((96, "({ double _da = u64_to_f64(_ma0), _db = u64_to_f64(_ma1); (_da != _da || _db != _db) ? CANONICAL_NAN_BITS : (_da == 0.0 && _db == 0.0) ? (_ma0 & _ma1) : (_db > _da ? _ma1 : _ma0); })")),
        _ => None,
    };
    if let Some((bid, expr)) = inline_math {
        let a0 = args[0];
        let _ = writeln!(out, "    {{ int _m_hit = 0;");
        if argc == 1 {
            let _ = writeln!(out, "      uint64_t _ma0 = r{a0};");
            let cond = if ctx.num_plan.is_num(inst_idx, a0) {
                format!("(r{obj} & PTAG_MASK) == PTAG_OBJECT")
            } else {
                format!("((r{obj} & PTAG_MASK) == PTAG_OBJECT) & (_ma0 < FIRST_TAG_BITS)")
            };
            let _ = writeln!(out, "      if (__builtin_expect({cond}, 1)) {{");
        } else {
            let a1 = args[1];
            let _ = writeln!(out, "      uint64_t _ma0 = r{a0}, _ma1 = r{a1};");
            let cond = if ctx.num_plan.is_num(inst_idx, a0) && ctx.num_plan.is_num(inst_idx, a1) {
                format!("(r{obj} & PTAG_MASK) == PTAG_OBJECT")
            } else {
                format!("((r{obj} & PTAG_MASK) == PTAG_OBJECT) & (_ma0 < FIRST_TAG_BITS) & (_ma1 < FIRST_TAG_BITS)")
            };
            let _ = writeln!(out, "      if (__builtin_expect({cond}, 1)) {{");
        }
        let _ = writeln!(out, "          const uint8_t *_mo = cage + (uint32_t)r{obj}; uint64_t _mhdr; memcpy(&_mhdr, _mo, 8);");
        let _ = writeln!(out, "          const PicEntry *_me = &ics[{ic}u].entries[0];");
        let _ = writeln!(out, "          if (__builtin_expect(((uint32_t)_mhdr & 0xffu) == CELL_OBJECT && (uint32_t)(_mhdr >> 32) == _me->shape_id && (_me->kind_epoch & 0xffu) == PIC_OWN_INLINE && _me->slot < ((uint32_t)_mhdr >> 16), 1)) {{");
        let _ = writeln!(out, "              uint32_t _msv; memcpy(&_msv, _mo + 16 + (size_t)_me->slot * 4u, 4);");
        let _ = writeln!(out, "              if (__builtin_expect((_msv & STAG_MASK) == STAG_OBJECT, 1)) {{");
        let _ = writeln!(out, "                  uint64_t _nfh; memcpy(&_nfh, cage + (_msv & ~7u), 8);");
        let _ = writeln!(out, "                  if (__builtin_expect(((uint32_t)_nfh & 0xffu) == CELL_NATIVE_FN && (uint32_t)(_nfh >> 32) == {bid}u, 1)) {{ r{dst} = {expr}; _m_hit = 1; }}");
        let _ = writeln!(out, "              }}");
        let _ = writeln!(out, "          }}");
        let _ = writeln!(out, "      }}");
        let _ = writeln!(out, "      if (__builtin_expect(!_m_hit, 0)) {{");
    }

    // Inline zero-IC fast path for `str.charCodeAt(i)` in AOT functions (avoids PIC + native
    // dispatch overhead in lexers/parsers/hashers while falling back on non-inline/OOB/monkey-patched).
    if atom_raw == Some(b"charCodeAt") && argc == 1 {
        let a0 = args[0];
        let _ = writeln!(out, "    {{ int _cc_hit = 0;");
        let _ = writeln!(out, "      if (__builtin_expect(((r{obj} & PTAG_MASK) == PTAG_STRING) & (r{a0} < FIRST_TAG_BITS), 1)) {{");
        let _ = writeln!(out, "          const PicEntry *_ce = &ics[{ic}u].entries[0];");
        let _ = writeln!(out, "          if (__builtin_expect(_ce->shape_id == SYNTH_SHAPE_STRING && (_ce->kind_epoch & 0xffu) == PIC_PROTO_INLINE && (_ce->kind_epoch >> 8) == (vm->proto_epoch & 0x00ffffffu), 1)) {{");
        let _ = writeln!(out, "              uint32_t _csv; memcpy(&_csv, cage + _ce->aux_u32 + 16 + (size_t)_ce->slot * 4u, 4);");
        let _ = writeln!(out, "              if (__builtin_expect((_csv & STAG_MASK) == STAG_OBJECT, 1)) {{");
        let _ = writeln!(out, "                  uint64_t _nfh; memcpy(&_nfh, cage + (_csv & ~7u), 8);");
        let _ = writeln!(out, "                  if (__builtin_expect(((uint32_t)_nfh & 0xffu) == CELL_NATIVE_FN && (uint32_t)(_nfh >> 32) == 73u, 1)) {{");
        let _ = writeln!(out, "                      const uint8_t *_sc = cage + (uint32_t)r{obj}; uint64_t _shdr; memcpy(&_shdr, _sc, 8);");
        let _ = writeln!(out, "                      if (__builtin_expect(((uint32_t)_shdr & (0xffu | FLAG_TWO_BYTE)) == CELL_STRING_INLINE, 1)) {{");
        let _ = writeln!(out, "                          uint32_t _slen = (uint32_t)(_shdr >> 32); double _di = u64_to_f64(r{a0});");
        let _ = writeln!(out, "                          if (__builtin_expect(_di >= 0.0 && _di < (double)_slen, 1)) {{ uint32_t _ii = (uint32_t)_di; if (__builtin_expect((double)_ii == _di, 1)) {{ r{dst} = f64_to_u64((double)_sc[16 + _ii]); _cc_hit = 1; }} }}");
        let _ = writeln!(out, "                      }}");
        let _ = writeln!(out, "                  }}");
        let _ = writeln!(out, "              }}");
        let _ = writeln!(out, "          }}");
        let _ = writeln!(out, "      }}");
        let _ = writeln!(out, "      if (__builtin_expect(!_cc_hit, 0)) {{");
    }

    let _ = writeln!(out, "    {{ uint64_t _cp_ov = r{obj}, _cp_cv = ETAG_UNDEFINED;");
    let get = if ctx.use_ool_helpers || fb_cold { "ibex_aot_get_callee" } else { "aot_get_callee" };
    let _ = writeln!(out, "      if (__builtin_expect(!{get}(vm, cage, _cp_ov, {atom}u, &ics[{ic}u], &_cp_cv), 0)) {{");
    let _ = write!(out, "          ");
    ctx.spill(out, live_in, pc);
    let _ = writeln!(out, " uint64_t _ot = _cp_ov; _cp_cv = ibex_slow_get_prop_for_call(vm, &_ot, {atom}u, &ics[{ic}u]); _cp_ov = _ot;");
    let _ = write!(out, "          ");
    ctx.check_slow(out, inst_idx, pc, live_in);
    out.push('\n');
    let _ = writeln!(out, "      }}");

    let chain = crate::method_chain::at_site(ctx, atom, dst, args);
    if let Some(code) = &chain {
        out.push_str(code);
        emit_dv_invalidate(out, &ctx.dv_plan, inst_idx);
        emit_glicm_invalidate(out, &ctx.glicm_plan, inst_idx);
        emit_ta_invalidate(out, &ctx.ta_plan, inst_idx);
        out.push_str(" } else {\n");
    }
    emit_direct_call(out, ctx, inst_idx, pc, len, dst, "_cp_cv", "_cp_ov", args, live_in, live_after, hint);
    if chain.is_some() { out.push_str("    }\n"); }
    let _ = writeln!(out, "    }}");
    if atom_raw == Some(b"charCodeAt") && argc == 1 {
        let _ = writeln!(out, "      }} }}");
    }
    if inline_math.is_some() {
        let _ = writeln!(out, "      }} }}");
    }
}

/// Emit `Construct` (`new Foo(...)`) with zero-frame speculative `fast_ctor` inlining (zero
/// caller spills/reloads on leaf constructors), guarded direct AOT constructor calls when hinted
/// in small functions, and `{prefix}_compact_construct_fast` fallback (which also dispatches
/// `fast_ctor` in large/compact modules without per-callsite bloat).
///
/// @ref LLP 0004#settled-decisions-post-blind-panel — speculative fast_ctor & guarded direct Construct
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_construct(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    inst_idx: usize,
    pc: usize,
    len: usize,
    dst: u8,
    base: u8,
    argc: u8,
    live_in: RegSet,
    live_after: RegSet,
) {
    let prefix = ctx.prefix;
    let post_pc = pc + len;
    let _ = writeln!(out, "    {{ uint64_t _cv = r{base}, _cret = ETAG_UNDEFINED;");
    let ctor_hint = if !ctx.large_unselected && argc <= 4 {
        resolve_ctor_hint_with_pgo(ctx, inst_idx, pc, len, base)
    } else {
        None
    };
    let inline_fast_ctor = !ctx.large_unselected
        && !ctx.use_ool_helpers
        && argc <= 4
        && ctor_hint.is_some_and(|id| ctx.hints.dispatch_ctor_set.contains(&id));
    let inline_direct_ctor = !inline_fast_ctor
        && !ctx.large_unselected
        && !ctx.compact_calls
        && !ctx.use_ool_helpers
        && argc <= 4
        && ctor_hint.is_some();
    // A branch may enter the second construction directly. Keep the
    // single-object fast path there even in a compact recursive function.
    let pair = argc == 2 && ctx.hints.has_pair && !inline_fast_ctor && !inline_direct_ctor
        && (ctx.large_unselected || [inst_idx.wrapping_sub(1), inst_idx + 1].iter().any(|&i| {
            ctx.fa.insts.get(i).is_some_and(|ins| matches!(ins.op, DecodedOp::Construct { argc: 2, .. }))
        }));
    let emit_fast = inline_fast_ctor || inline_direct_ctor || pair;

    if pair {
        let a = usize::from(base) + 2;
        let b = a + 1;
        let _=writeln!(out,"      if (budget>1u && vm->aot_depth<IBEX_AOT_MAX_DEPTH && fp+1<vm->frames_end &&
          vm->reg_stack_end-(fp->regs+fp->num_regs)>=24 &&
          {prefix}_pair(vm,cage,_cv,r{a},r{b},&_cret)) {{ --budget; }} else {{");
    } else if inline_fast_ctor {
        let kid = ctor_hint.unwrap();
        let arg = |i: u8| {
            if i < argc {
                format!("r{}", (base as usize) + 2 + (i as usize))
            } else {
                "ETAG_UNDEFINED".to_owned()
            }
        };
        let (a0, a1, a2, a3) = (arg(0), arg(1), arg(2), arg(3));
        let _ = writeln!(out, "      int _cdone = 0;");
        let _ = writeln!(out, "      if (__builtin_expect(budget > 1u && vm->aot_depth < IBEX_AOT_MAX_DEPTH && fp + 1 < vm->frames_end && (size_t)(vm->reg_stack_end - (fp->regs + fp->num_regs)) >= 24u, 1)) {{");
        let _ = writeln!(out, "          uint32_t _np0 = vm->nursery_ptr, _cfid = 0u; uint64_t _inst_v = 0u;");
        let _ = writeln!(out, "          if (__builtin_expect({prefix}_try_alloc_ctor_inst(vm, cage, _cv, &_cfid, &_inst_v), 1)) {{");
        let _ = writeln!(out, "              int _ok = (__builtin_expect(_cfid == {kid}u && vm->funcs[{kid}u].aot_fn == {prefix}_fn_{kid}, 1)) ? {prefix}_fast_ctor_{kid}(vm, cage, (uint32_t)_cv, vm->funcs[{kid}u].ics, _inst_v, {a0}, {a1}, {a2}, {a3}, &_cret) : {prefix}_dispatch_fast_ctor(vm, cage, _cfid, (uint32_t)_cv, _inst_v, {a0}, {a1}, {a2}, {a3}, &_cret);");
        let _ = writeln!(out, "              if (__builtin_expect(_ok, 1)) {{ --budget; if (__builtin_expect((_cret & PTAG_MASK) != PTAG_OBJECT, 1)) _cret = _inst_v; _cdone = 1; }}");
        let _ = writeln!(out, "              else {{ vm->nursery_ptr = _np0; }}");
        let _ = writeln!(out, "          }}");
        let _ = writeln!(out, "      }}");
        let _ = writeln!(out, "      if (__builtin_expect(!_cdone, 0)) {{");
    } else if inline_direct_ctor {
        let kid = ctor_hint.unwrap();
        let _ = writeln!(out, "      int _cdone = 0;");
        let _ = writeln!(out, "      if (__builtin_expect(budget > 1u && (_cv & PTAG_MASK) == PTAG_OBJECT, 1)) {{");
        let _ = writeln!(out, "          const uint8_t *_cl = cage + (uint32_t)_cv; uint64_t _cw0; memcpy(&_cw0, _cl, 8);");
        let _ = writeln!(out, "          if (__builtin_expect((uint8_t)_cw0 == CELL_CLOSURE && (uint32_t)(_cw0 >> 32) == {kid}u, 1)) {{");
        let _ = writeln!(out, "              uint32_t _ish, _cpr, _cmod; memcpy(&_ish, _cl + 12u, 4); memcpy(&_cpr, _cl + 16u, 4); memcpy(&_cmod, _cl + 20u, 4);");
        let _ = writeln!(out, "              if (__builtin_expect(_ish != 0u && _cpr != 0u && _cmod == vm->cur_module_id && {kid}u < vm->num_funcs, 1)) {{");
        let _ = writeln!(out, "                  FuncExecMeta *_cfm = &vm->funcs[{kid}u]; CallFrame *_nxt = fp + 1; uint64_t *_nr = fp->regs + fp->num_regs; uint16_t _nregs = _cfm->num_regs;");
        let _ = writeln!(out, "                  uint16_t _fregs = {argc}u > (uint32_t)_nregs ? (uint16_t){argc}u : _nregs; uint64_t _inst_v = ETAG_UNDEFINED;");
        let _ = writeln!(out, "                  if (__builtin_expect(_cfm->aot_fn == {prefix}_fn_{kid} && _cfm->code != NULL && (_cfm->flags & (FUNC_FLAG_NON_CONSTRUCTOR_MASK | FUNC_FLAG_DERIVED_CTOR)) == 0u && vm->aot_depth < IBEX_AOT_MAX_DEPTH && _nxt < vm->frames_end && (size_t)(vm->reg_stack_end - _nr) >= (size_t)_fregs && inline_alloc_ctor_inst(vm, cage, _ish, _cpr, _cfm->ctor_inline_cap, &_inst_v), 1)) {{");
        let _ = write!(out, "                      ");
        ctx.spill(out, live_after, pc);
        out.push('\n');
        for i in 0..argc {
            let arg_r = base + 2 + i;
            let _ = writeln!(out, "                      _nr[{i}u] = r{arg_r};");
        }
        let _ = writeln!(out, "                      if ({argc}u < (uint32_t)_nregs) {prefix}_fill_undef(_nr, {argc}u, _nregs);");
        let _ = writeln!(out, "                      _nxt->saved_ip = fm->code + {post_pc}u; _nxt->saved_regs = fp->regs; _nxt->saved_ics = fm->ics;");
        let _ = writeln!(out, "                      _nxt->regs = _nr; _nxt->closure = _cv; _nxt->this_val = _inst_v;");
        let _ = writeln!(out, "                      uint64_t _fmeta = (uint64_t){kid}u | ((uint64_t)_fregs << 32) | ((uint64_t){dst}u << 48) | ((uint64_t){len}u << 56);");
        let _ = writeln!(out, "                      memcpy(&_nxt->fn_id, &_fmeta, 8); _nxt->argc = {argc}u; _nxt->mod_id = _cmod | 0x80000000u;");
        let _ = writeln!(out, "                      vm->fp = _nxt; vm->fuel_budget_left = --budget; vm->aot_depth++; int32_t _cst = {prefix}_fn_{kid}(vm, _nxt, &_cret); vm->aot_depth--;");
        let _ = writeln!(out, "                      if (__builtin_expect(_cst == DISPATCH_BUDGET, 0)) return DISPATCH_BUDGET;");
        let _ = writeln!(out, "                      budget = vm->fuel_budget_left; vm->fp = fp;");
        let _ = writeln!(out, "                      if (__builtin_expect(_cst != DISPATCH_OK, 0)) AOT_EXIT(_cst, {pc}u);");
        let _ = writeln!(out, "                      if (__builtin_expect((_cret & PTAG_MASK) != PTAG_OBJECT, 1)) _cret = _nxt->this_val;");
        let _ = write!(out, "                      ");
        ctx.reload(out, live_after);
        let _ = writeln!(out, " _cdone = 1;");
        let _ = writeln!(out, "                  }}");
        let _ = writeln!(out, "              }}");
        let _ = writeln!(out, "          }}");
        let _ = writeln!(out, "      }}");
        let _ = writeln!(out, "      if (__builtin_expect(!_cdone, 0)) {{");
    }
    let args = if argc == 0 {
        "NULL".to_owned()
    } else if argc <= 8 && !ctx.frame_backed {
        let vals: Vec<String> = (0..argc).map(|i| format!("r{}", (base as usize) + 2 + (i as usize))).collect();
        format!("(const uint64_t[]){{ {} }}", vals.join(", "))
    } else {
        format!("&fp->regs[{base}u + 2u]")
    };
    let _ = write!(out, "      ");
    spill_call_regs(out, ctx, inst_idx, if argc <= 8 { live_after } else { live_in });
    let site = call_site(pc, len, dst, argc as usize);
    let ctor_helper = if inline_fast_ctor {
        "ibex_aot_compact_construct".to_owned()
    } else {
        format!("{prefix}_compact_construct_fast")
    };
    let _ = write!(out, " int32_t _cst = {ctor_helper}(vm, fp, _cv, {args}, {site}, &_cret); ");
    ctx.check_call(out, inst_idx, pc, live_after);
    if emit_fast {
        let _ = writeln!(out, "\n      }}");
    }
    emit_dv_invalidate(out, &ctx.dv_plan, inst_idx);
    emit_glicm_invalidate(out, &ctx.glicm_plan, inst_idx);
    emit_ta_invalidate(out, &ctx.ta_plan, inst_idx);
    let _ = writeln!(out, " r{dst} = _cret; }}");
}

// @ref LLP 0004#closure-and-argument-groups-2026-12-12 — keep small recursive
// builders on direct calls and inline global loads even in a large script.
pub(crate) fn recursive_builder(ctx: &EmitCtx<'_>) -> bool {
    ctx.large_unselected
        && !ctx.frame_backed
        && ctx.fa.insts.len() <= 40
        && ctx
            .fa
            .insts
            .iter()
            .any(|i| matches!(i.op, DecodedOp::Construct { .. }))
        && ctx.fa.insts.iter().enumerate().any(|(i, inst)| {
            let callee = match inst.op {
                DecodedOp::Call1 { callee, .. } | DecodedOp::Call2 { callee, .. } => callee,
                _ => return false,
            };
            resolve_call_hint(ctx, i, callee) == Some(ctx.fa.fn_id)
        })
}

// A call on a list terminator need not spill the caller or initialize a
// callee frame. Only forward jumps after the null test may precede return.
// @ref LLP 0004#closure-and-argument-groups-2026-12-12 — guard the function
// identity and retain normal frame construction at a fuel boundary.
fn null_base_case(ctx: &EmitCtx<'_>, id: u32, args: &[u8], dst: u8) -> Option<String> {
    use DecodedOp::*;
    let f = ctx.hints.analyses.get(id as usize)?.as_ref()?;
    if f.meta.flags != 0 || !f.handlers.is_empty() || f.meta.num_params as usize != args.len() {
        return None;
    }
    let LoadNull(z) = f.insts.first()?.op else { return None };
    let JStrictNeq { a, b, target } = f.insts.get(1)?.op else { return None };
    if z != b || z == a || target <= f.insts[1].pc {
        return None;
    }
    let input = args.get(a as usize)?;
    let mut i = 2;
    let mut result = a;
    if let LoadNull(r) = f.insts.get(i)?.op {
        result = r;
        i += 1;
    }
    if let Jmp { target } = f.insts.get(i)?.op {
        if target <= f.insts[i].pc {
            return None;
        }
        i = *f.pc_to_idx.get(&target)?;
    }
    if !matches!(f.insts.get(i)?.op, Ret(r) if r == result) {
        return None;
    }
    let prefix = ctx.prefix;
    Some(format!("              if (r{input} == ETAG_NULL && _cfid == {id}u && _cfm->aot_fn == {prefix}_fn_{id} && budget > 1u && !vm->gc_stress) {{ /* inline null base case */
                  --budget; r{dst} = ETAG_NULL; _called = 1;
              }} else {{\n"))
}
