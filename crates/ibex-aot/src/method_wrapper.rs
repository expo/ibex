//! Inline short methods which delegate to read-only leaves. A miss can
//! restart the wrapper up to its single, optional trailing field write.
//! @ref LLP 0004#settled-decisions-post-blind-panel — reserve both frames and all call fuel before committing

use super::{DecodedOp::*, EmitCtx, FuncAnalysis};
use crate::emit::loop_fast::Context;
use std::fmt::Write;
#[path = "method_copy.rs"]
pub(crate) mod method_copy;
#[path = "method_reader.rs"]
mod method_reader;
#[path = "method_trim.rs"]
mod method_trim;

fn reader(ctx: &Context<'_>, id: u32, argc: usize) -> bool {
    if !ctx.module.dispatch_leaf_set.contains(&id) {
        return false;
    }
    let Some(fa) = &ctx.module.analyses[id as usize] else {
        return false;
    };
    usize::from(fa.meta.num_params) == argc
        && fa.meta.flags
            & (ibex_bc::FUNC_FLAG_ASYNC
                | ibex_bc::FUNC_FLAG_GENERATOR
                | ibex_bc::FUNC_FLAG_CLASS_CTOR)
            == 0
        && !fa.insts.iter().any(|i| {
            matches!(
                i.op,
                PutById { .. }
                    | PutOwnBySlot { .. }
                    | NewObjectWithBuffer { .. }
                    | CallProp0 { .. }
                    | CallProp1 { .. }
                    | CallProp2 { .. }
                    | CallBuiltin { .. }
            )
        })
}

pub(crate) fn guard_closure(out: &mut String, cv: &str, prefix: &str, id: u32) {
    let _ = writeln!(
        out,
        "        if (({cv} & PTAG_MASK) != PTAG_OBJECT) break;
        {{ uint8_t *_p = cage + (uint32_t){cv}; uint64_t _h; memcpy(&_h, _p, 8);
          if ((uint8_t)_h != CELL_CLOSURE || (uint32_t)(_h >> 32) != {id}u) break;
          uint32_t _mod; memcpy(&_mod, _p + 20, 4);
          if (_mod != vm->cur_module_id || vm->funcs[{id}u].aot_fn != {prefix}_fn_{id}) break; }}"
    );
}

pub(crate) fn wrapper(
    ctx: &Context<'_>,
    fa: &FuncAnalysis,
    args: &[u8],
    dst: u8,
    allow_tail: bool,
) -> Option<String> {
    if !fa.handlers.is_empty()
        || fa.has_loops
        || fa.is_fast_leaf
        || fa.insts.len() > 10
        || fa.meta.num_regs > 12
        || usize::from(fa.meta.num_params) != args.len()
        || fa.meta.flags
            & (ibex_bc::FUNC_FLAG_ASYNC
                | ibex_bc::FUNC_FLAG_GENERATOR
                | ibex_bc::FUNC_FLAG_NEEDS_ARGC
                | ibex_bc::FUNC_FLAG_CLASS_CTOR)
            != 0
    {
        return None;
    }

    let (ret, body) = fa.insts.split_last()?;
    let result = match ret.op {
        Ret(r) => format!("_w{r}"),
        RetUndef => "ETAG_UNDEFINED".to_string(),
        _ => return None,
    };
    let calls = body
        .iter()
        .filter(|i| matches!(i.op, CallProp0 { .. } | CallProp1 { .. } | CallProp2 { .. }))
        .count();
    if !(1..=2).contains(&calls) {
        return None;
    }
    let cost = calls + 1;
    let id = fa.fn_id;
    let prefix = ctx.prefix;
    let mut out = String::new();
    writeln!(
        out,
        "      do {{ /* inline method wrapper {id} */
        if (budget <= {cost}u || vm->aot_depth + 1u >= IBEX_AOT_MAX_DEPTH ||
            vm->frames_end - fp < 3 || vm->reg_stack_end - (fp->regs + fp->num_regs) < 36) break;"
    )
    .ok()?;
    guard_closure(&mut out, "_cp_cv", prefix, id);
    writeln!(out, "        Pic4 *_wic = vm->funcs[{id}u].ics;").ok()?;
    for r in 0..fa.meta.num_regs {
        let v = args
            .get(r as usize)
            .map_or_else(|| "ETAG_UNDEFINED".to_owned(), |a| format!("r{a}"));
        writeln!(out, "        uint64_t _w{r} = {v};").ok()?;
    }
    for (i, inst) in body.iter().enumerate() {
        match inst.op {
            LoadThis(r) => writeln!(out, "        _w{r} = _cp_ov;").ok()?,
            Mov { dst, src } => writeln!(out, "        _w{dst} = _w{src};").ok()?,
            GetById { dst, obj, ic, .. } => {
                writeln!(
                    out,
                    "        {{ const PicEntry *_e = _wic[{ic}u].entries;
          if ((_w{obj} & PTAG_MASK) != PTAG_OBJECT) break;
          uint8_t *_p = cage + (uint32_t)_w{obj}; uint64_t _h; memcpy(&_h, _p, 8);
          if ((uint8_t)_h != CELL_OBJECT || _e->shape_id != (uint32_t)(_h >> 32) ||
              (_e->kind_epoch & 255u) != PIC_OWN_INLINE || _e->slot >= (uint16_t)(_h >> 16)) break;
          uint32_t _sv; memcpy(&_sv, _p + OFF_OBJ_SLOTS + 4u * _e->slot, 4);
          _w{dst} = unpack_sv(cage, _sv); }}"
                )
                .ok()?;
            }
            // A boolean predicate can select between two already evaluated
            // values. No fallible operation may follow a committed write.
            JFalse { cond, target } if body.len() == i + 4 => {
                let Mov { dst, src: yes } = body[i + 1].op else {
                    return None;
                };
                let Jmp { target: end } = body[i + 2].op else {
                    return None;
                };
                let Mov {
                    dst: other,
                    src: no,
                } = body[i + 3].op
                else {
                    return None;
                };
                if target != body[i + 3].pc || end != ret.pc || dst != other {
                    return None;
                }
                writeln!(
                    out,
                    "        if (_w{cond} != ETAG_TRUE && _w{cond} != ETAG_FALSE) break;
        _w{dst} = _w{cond} == ETAG_TRUE ? _w{yes} : _w{no};"
                )
                .ok()?;
                break;
            }
            CallProp0 { dst, obj, ic, atom }
            | CallProp1 {
                dst, obj, ic, atom, ..
            }
            | CallProp2 {
                dst, obj, ic, atom, ..
            } => {
                let (arg, arg2) = match inst.op {
                    CallProp1 { a0, .. } => (Some(a0), None),
                    CallProp2 { a0, a1, .. } => (Some(a0), Some(a1)),
                    _ => (None, None),
                };
                let argc = usize::from(arg.is_some()) + usize::from(arg2.is_some());
                let tail = allow_tail && i + 1 == body.len();
                let candidates = ctx
                    .module
                    .method_targets
                    .get(&atom)?
                    .iter()
                    .copied()
                    .filter(|&id| reader(ctx, id, argc) || (tail && array_tail(ctx, id, argc)));
                // A method returning a selected field can share a name with
                // a simple getter. Prefer the larger target on a tie.
                let leaf = candidates.max_by_key(|&id| {
                    ctx.module.analyses[id as usize]
                        .as_ref()
                        .unwrap()
                        .meta
                        .code_len
                })?;
                let b = arg2.map_or_else(|| "ETAG_UNDEFINED".to_owned(), |r| format!("_w{r}"));
                let a = arg.map_or_else(|| "ETAG_UNDEFINED".to_owned(), |r| format!("_w{r}"));
                writeln!(
                    out,
                    "        {{ uint64_t _inner;
          if (!aot_get_callee(vm, cage, _w{obj}, {atom}u, &_wic[{ic}u], &_inner)) break;"
                )
                .ok()?;
                guard_closure(&mut out, "_inner", prefix, leaf);
                writeln!(out,"          if (!{prefix}_fast_leaf_{leaf}(vm, cage, (uint32_t)_inner, vm->funcs[{leaf}u].ics, _w{obj}, {a}, {b}, ETAG_UNDEFINED, &_w{dst})) break; }}").ok()?;
            }
            PutById { obj, val, ic, .. } if i + 1 == body.len() => {
                writeln!(out,"        {{ const PicEntry *_e = _wic[{ic}u].entries;
          if ((_w{obj} & PTAG_MASK) != PTAG_OBJECT) break;
          uint8_t *_p = cage + (uint32_t)_w{obj}; uint64_t _h; memcpy(&_h, _p, 8);
          if (((uint32_t)_h & (255u | FLAG_FROZEN)) != CELL_OBJECT || _e->shape_id != (uint32_t)(_h >> 32) ||
              (_e->kind_epoch & 255u) != PIC_OWN_INLINE || _e->slot >= (uint16_t)(_h >> 16)) break;
          uint32_t _sv; if (!try_pack_sv_fast(vm, cage, _w{val}, &_sv)) break;
          memcpy(_p + OFF_OBJ_SLOTS + 4u * _e->slot, &_sv, 4);
          check_write_barrier(vm, cage, (uint32_t)_w{obj}, _sv); }}").ok()?;
            }
            _ => return None,
        }
    }
    writeln!(
        out,
        "        r{dst} = {result}; budget -= {cost}u; _wrapped = 1;
      }} while (0);"
    )
    .ok()?;
    Some(out)
}

fn array_tail(ctx: &Context<'_>, id: u32, argc: usize) -> bool {
    ctx.module.dispatch_leaf_set.contains(&id)
        && ctx.module.analyses[id as usize].as_ref().is_some_and(|fa| {
            usize::from(fa.meta.num_params) == argc
                && crate::fast_leaf::is_array_tail_leaf(ctx.view, fa)
        })
}

// A CallThis can be separated from its method lookup by argument loads.
// This is only a target hint. The closure value is guarded at the call.
pub(crate) fn method_atom(fa: &FuncAnalysis, site: usize) -> Option<u16> {
    method_atom_within(fa, site, 6)
}

pub(crate) fn method_atom_within(fa: &FuncAnalysis, site: usize, window: usize) -> Option<u16> {
    let callee = match fa.insts[site].op {
        CallProp0 { atom, .. } | CallProp1 { atom, .. } | CallProp2 { atom, .. } => {
            return Some(atom);
        }
        CallThis1 { callee, .. } | CallThis2 { callee, .. } => callee,
        _ => return None,
    };
    for inst in fa.insts[..site].iter().rev().take(window) {
        if let GetById { dst, atom, .. } = inst.op
            && dst == callee
        {
            return Some(atom);
        }
        if crate::analyze::op_use_def(inst.op, fa.meta.num_regs)
            .1
            .contains(callee)
        {
            break;
        }
    }
    None
}

pub(super) fn at_site(ctx: &EmitCtx<'_>, site: usize, dst: u8, args: &[u8]) -> Option<String> {
    if let Some(targets) = ctx.hints.method_targets.get(&method_atom(ctx.fa, site)?)
        && let Some(s) = targets.iter().take(6).find_map(|&id| {
            let f = ctx.hints.analyses[id as usize].as_ref()?;
            if args.is_empty()
                && let Some(s) = method_trim::emit(ctx, f, dst)
            {
                return Some(s);
            }
            method_reader::emit(ctx, f, site, dst, args)
        })
    {
        return Some(s);
    }
    if ctx.use_ool_helpers {
        return None;
    }
    let targets = ctx.hints.method_targets.get(&method_atom(ctx.fa, site)?)?;
    if targets
        .iter()
        .any(|id| ctx.hints.dispatch_leaf_set.contains(id))
    {
        return None;
    }
    let call = Context { module: ctx.hints.module?, view: ctx.view, fa: ctx.fa, prefix: ctx.prefix };
    targets.iter().take(6).find_map(|&id| {
        wrapper(
            &call,
            ctx.hints.analyses[id as usize].as_ref()?,
            args,
            dst,
            true,
        )
    })
}
