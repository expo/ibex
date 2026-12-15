//! Zero-frame calls to standalone affine countdown kernels. After the
//! integer prefix has made a store, finish on the infallible dense double
//! path. Only entry guards can return a miss to the caller.
//! @ref LLP 0004#settled-decisions-post-blind-panel — reserve the call and every backedge before entering
use super::{Bound, detect, emit_array_guard, emit_chunk, words};
use crate::analyze::{DecodedOp::*, FuncAnalysis};
use crate::emit::EmitCtx;
use std::fmt::Write;

pub(crate) fn helpers(
    out: &mut String,
    view: &ibex_bc::ModuleView<'_>,
    analyses: &[Option<FuncAnalysis>],
    prefix: &str,
) -> Vec<u32> {
    let mut neon = false;
    analyses
        .iter()
        .flatten()
        .filter_map(|fa| {
            let code = helper(view, fa, prefix)?;
            if !neon && code.contains("IBEX_WORD_NEON") {
                out.push_str("#if defined(__aarch64__) && defined(__ARM_NEON)\n#include <arm_neon.h>\n#define IBEX_WORD_NEON 1\n#endif\n");
                neon = true;
            }
            out.push_str(&code);
            Some(fa.fn_id)
        })
        .take(4)
        .collect()
}

fn helper(view: &ibex_bc::ModuleView<'_>, fa: &FuncAnalysis, prefix: &str) -> Option<String> {
    let arity = fa.meta.num_params;
    if !(4..=8).contains(&arity)
        || !fa.has_loops
        || fa.meta.num_regs > 24
        || arity > fa.meta.num_regs
        || !fa.handlers.is_empty()
        || fa.meta.flags
            & (ibex_bc::FUNC_FLAG_ASYNC
                | ibex_bc::FUNC_FLAG_GENERATOR
                | ibex_bc::FUNC_FLAG_NEEDS_ARGC
                | ibex_bc::FUNC_FLAG_CLASS_CTOR)
            != 0
    {
        return None;
    }
    let top = fa.insts.len().checked_sub(6)?;
    let Ret(result) = fa.insts.last()?.op else {
        return None;
    };
    let plan = detect(fa, top)?;
    if !matches!(plan.bound, Bound::Countdown) {
        return None;
    }
    let prelude = &fa.insts[..top.checked_sub(plan.body.len() + 1)?];
    let Jmp { target } = fa.insts[prelude.len()].op else {
        return None;
    };
    if target != fa.insts[top].pc || prelude.len() > 12 {
        return None;
    }
    let mut cursors = crate::analyze::RegSet::EMPTY;
    for &(_, r, _) in plan.accesses.values() {
        cursors.insert(r);
    }
    let saved = plan.written.intersect(fa.live_in[top]).difference(cursors);
    if !saved.contains(result) {
        return None;
    }
    let mut body = String::new();
    if !words::emit(&mut body, &plan, cursors, saved) {
        return None;
    }
    let id = fa.fn_id;
    let mut out = format!(
        "static inline __attribute__((unused)) int {prefix}_word_call_{id}(uint8_t *cage, const Pic4 *ics, uint32_t *fuel, uint64_t *ret, uint64_t tv"
    );
    for r in 0..arity {
        write!(out, ", uint64_t r{r}").ok()?;
    }
    out.push_str(") {\n    do {\n");
    for r in arity..fa.meta.num_regs {
        writeln!(out, "        uint64_t r{r} = ETAG_UNDEFINED;").ok()?;
    }
    for inst in prelude {
        match inst.op {
            LoadThis(dst) => writeln!(out, "        r{dst} = tv;").ok()?,
            Mov { dst, src } => writeln!(out, "        r{dst} = r{src};").ok()?,
            GetById { dst, obj, ic, .. } => {
                writeln!(
                    out,
                    "        {{ const PicEntry *e = ics[{ic}].entries;
          if ((r{obj} & PTAG_MASK) != PTAG_OBJECT) break;
          const uint8_t *p = cage + (uint32_t)r{obj}; uint64_t h; memcpy(&h, p, 8);
          if ((uint8_t)h != CELL_OBJECT || !e->shape_id || e->shape_id != (uint32_t)(h >> 32) ||
              (e->kind_epoch & 255u) != PIC_OWN_INLINE || e->slot >= (uint16_t)(h >> 16)) break;
          uint32_t sv; memcpy(&sv, p + OFF_OBJ_SLOTS + 4u * e->slot, 4);
          r{dst} = unpack_sv(cage, sv); }}"
                )
                .ok()?;
            }
            BitAndU16N { dst, src, imm } => writeln!(
                out,
                "        if (r{src} >= FIRST_TAG_BITS) break;
        r{dst} = f64_to_u64((double)(js_to_i32(u64_to_f64(r{src})) & {imm}u));"
            )
            .ok()?,
            ShrI8 { dst, src, imm } if imm < 32 => writeln!(
                out,
                "        if (r{src} >= FIRST_TAG_BITS) break;
        r{dst} = f64_to_u64((double)(js_to_i32(u64_to_f64(r{src})) >> {imm}u));"
            )
            .ok()?,
            _ => return None,
        }
    }
    for r in plan.inputs.union(plan.written).iter() {
        if plan.inputs.contains(r) {
            writeln!(
                out,
                "        if (r{r} >= FIRST_TAG_BITS) break; double _d{r} = u64_to_f64(r{r});"
            )
            .ok()?;
        } else {
            writeln!(out, "        double _d{r};").ok()?;
        }
    }
    let n = plan.counter;
    writeln!(
        out,
        "        if (!(_d{n} >= 1.0 && _d{n} <= 2147483647.0 && trunc(_d{n}) == _d{n})) break;
        uint32_t _count = (uint32_t)_d{n}, _i = 0;
        if (*fuel <= _count + 1u) break;"
    )
    .ok()?;
    for r in plan.arrays.iter() {
        emit_array_guard(&mut out, r, false);
    }
    for (&at, &(obj, r, off)) in &plan.accesses {
        writeln!(
            out,
            "        double _key{at} = _d{r} + ({off});
        if (!(_key{at} >= 0 && _key{at} + _count <= _len{obj} && trunc(_d{r}) == _d{r})) break;"
        )
        .ok()?;
    }
    for r in saved.iter() {
        writeln!(out, "        double _last{r};").ok()?;
    }
    out.push_str(&body);
    for r in saved.iter() {
        writeln!(out, "        if (_i) _d{r} = _last{r};").ok()?;
    }
    for r in cursors.iter() {
        writeln!(out, "        if (_i) _d{r} += _i;").ok()?;
    }
    emit_chunk(&mut out, view, &plan, saved, false);
    writeln!(
        out,
        "        *ret = f64_to_u64(_last{result}); *fuel -= _count + 1u; return 1;
    }} while (0); return 0;
}}"
    )
    .ok()?;
    Some(out)
}

pub(crate) fn emit(out: &mut String, ctx: &EmitCtx<'_>, argc: u8, base: u8, dst: u8) -> bool {
    if !(4..=8).contains(&argc) {
        return false;
    }
    let prefix = ctx.prefix;
    let mut any = false;
    for &id in &ctx.hints.word_calls {
        let Some(fa) = &ctx.hints.analyses[id as usize] else {
            continue;
        };
        if fa.meta.num_params != u16::from(argc) {
            continue;
        }
        any = true;
        let regs = fa.meta.num_regs;
        let _ = write!(
            out,
            "              if (_cfid == {id}u && vm->funcs[{id}u].aot_fn == {prefix}_fn_{id} &&
                  vm->aot_depth < IBEX_AOT_MAX_DEPTH && fp + 1 < vm->frames_end &&
                  vm->reg_stack_end - (fp->regs + fp->num_regs) >= {regs} &&
                  {prefix}_word_call_{id}(cage, vm->funcs[{id}u].ics, &budget, &r{dst}"
        );
        for r in 1..=argc + 1 {
            let _ = write!(out, ", r{}", u16::from(base) + u16::from(r));
        }
        out.push_str(")) _called = 1;\n");
    }
    if any {
        out.push_str("              if (__builtin_expect(!_called, 0)) {\n");
    }
    any
}
