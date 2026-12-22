//! @ref LLP 0004#literal-initialization-and-string-addition — build one
//! Latin-1 result for a short, effect-free chain of numeric interpolations.
use super::{EmitCtx, named_native_call};
use crate::analyze::{DecodedOp::*, op_use_def};
use std::fmt::Write;

struct Text {
    body: String,
    capacity: usize,
    numbers: usize,
}

impl Text {
    fn literal(&mut self, ctx: &EmitCtx<'_>, sid: u32) -> Option<()> {
        let entry = ctx.view.string_entry(sid)?;
        if entry.is_two_byte || entry.raw.len() > 64 {
            return None;
        }
        self.capacity += entry.raw.len();
        if !entry.raw.is_empty() {
            let bytes = entry
                .raw
                .iter()
                .map(u8::to_string)
                .collect::<Vec<_>>()
                .join(",");
            let n = entry.raw.len();
            writeln!(
                self.body,
                "memcpy(text + pos, (const uint8_t[]){{{bytes}}}, {n}u); pos += {n}u;"
            )
            .ok()?;
        }
        Some(())
    }

    fn number(&mut self, r: u8) {
        self.capacity += 12;
        self.numbers += 1;
        let _ = writeln!(
            self.body,
            "{{
    double x = u64_to_f64(r{r});
    if (!(x >= -2147483648.0 && x <= 2147483647.0) || x != (double)(int32_t)x) FL_BAIL();
    int32_t v = (int32_t)x;
    if ((uint32_t)v < 10u) text[pos++] = (uint8_t)('0' + v);
    else if ((uint32_t)v < 100u) {{
        text[pos++] = (uint8_t)('0' + v / 10);
        text[pos++] = (uint8_t)('0' + v % 10);
    }} else pos += inline_fmt_i32_ascii(v, text + pos);
}}"
        );
    }
}

pub(super) fn emit(out: &mut String, ctx: &EmitCtx<'_>) -> Option<()> {
    let fa = ctx.fa;
    let regs = fa.meta.num_regs;
    let (ret, code) = fa.insts.split_last()?;
    let Ret(result) = ret.op else { return None };
    if ctx.has_frame_slots
        || !fa.needs_cage
        || !fa.handlers.is_empty()
        || fa.has_loops
        || regs > 32
        || code.len() > 80
        || fa.live_in.first()?.iter().any(|r| r >= 4)
        || fa.meta.flags & (ibex_bc::FUNC_FLAG_ASYNC | ibex_bc::FUNC_FLAG_GENERATOR) != 0
        || !code
            .iter()
            .any(|i| matches!(i.op, CallBuiltin { bid: 549, .. }))
        || !super::loop_fast::distinct_sites(fa)
    {
        return None;
    }
    let mut text = Text {
        body: String::new(),
        capacity: 0,
        numbers: 0,
    };
    let mut literals = [None; 256];
    let mut started = false;
    for (i, inst) in code.iter().enumerate() {
        let op = inst.op;
        let (uses, defs) = op_use_def(op, regs);
        // Every intermediate string is private and consumed exactly once, by
        // the next addition. Never allow a numeric op to observe its register.
        if let Add { dst, a, b } = op
            && dst == result
            && a == result
            && b != result
            && (started || literals[a as usize].is_some())
        {
            if !started {
                text.literal(ctx, literals[a as usize].take()?)?;
                started = true;
            }
            if let Some(sid) = literals[b as usize] {
                text.literal(ctx, sid)?;
            } else {
                text.number(b);
            }
            continue;
        }
        if started && (uses.contains(result) || defs.contains(result)) {
            return None;
        }
        for r in defs.iter() {
            literals[r as usize] = None;
        }
        let s = &mut text.body;
        match op {
            LoadStr { dst, sid } => {
                literals[dst as usize] = Some(sid);
                crate::fast_leaf::emit_scalar(s, ctx.view, op);
            }
            CallBuiltin {
                dst,
                bid: 549,
                base,
                argc: 1,
            } => {
                writeln!(
                    s,
                    "if (r{base} >= FIRST_TAG_BITS) FL_BAIL(); r{dst} = r{base};"
                )
                .ok()?;
            }
            GetById { dst, obj, ic, .. } => {
                writeln!(s, "if ((r{obj} & PTAG_MASK) != PTAG_OBJECT || cage[(uint32_t)r{obj}] != CELL_OBJECT ||
                    !inline_pic_get_own_props(cage, (uint32_t)r{obj}, &ics[{ic}], &r{dst})) FL_BAIL();").ok()?;
            }
            CallThis1 { dst, callee, .. } | CallThis2 { dst, callee, .. } => {
                let (bid, expr) = named_native_call(ctx, i)?;
                if !bid.starts_with("BID_MATH_") {
                    return None;
                }
                writeln!(
                    s,
                    "{{
                    uint64_t _nret;
                    if ((r{callee} & PTAG_MASK) != PTAG_OBJECT) FL_BAIL();
                    const uint8_t *fn = cage + (uint32_t)r{callee};
                    if (*fn != CELL_NATIVE_FN || rd_u32(fn + 4) != {bid} ||
                        rd_u32(fn + OFF_NF_BOUND_CAP) || !({expr})) FL_BAIL();
                    r{dst} = _nret;
                }}"
                )
                .ok()?;
            }
            LoadThis(_) => return None,
            _ if crate::fast_leaf::emit_scalar(s, ctx.view, op) => {}
            _ => return None,
        }
    }
    if text.numbers < 2 || text.capacity > 128 {
        return None;
    }
    let max_bytes = (16 + text.capacity + 7) & !7;
    writeln!(
        out,
        "    {{ /* numeric interpolation */
        uint32_t off = vm->nursery_ptr;
        if (vm->gc_stress || !off || off > vm->nursery_end || vm->nursery_end - off < {max_bytes}u)
            goto interpolation_miss;
        uint8_t *text = cage + off + 16u;
        uint32_t pos = 0;
        uint32_t cl_off = (uint32_t)fp->closure; (void)cl_off;
#define FL_BAIL() goto interpolation_miss"
    )
    .ok()?;
    // Keep the entry arguments untouched for an ordinary retry, even if a
    // register is overwritten by a guard late in the function.
    for r in 0..regs {
        let init = if fa.live_in[0].contains(r as u8) {
            format!("a{r}")
        } else {
            "ETAG_UNDEFINED".into()
        };
        writeln!(
            out,
            "        uint64_t r{r} __attribute__((unused)) = {init};"
        )
        .ok()?;
    }
    out.push_str(&text.body);
    out.push_str(
        "#undef FL_BAIL
        uint64_t h[2] = {CELL_STRING_INLINE | ((uint64_t)pos << 32), (uint64_t)pos << 32};
        memcpy(cage + off, h, sizeof h);
        uint32_t aligned = (pos + 7u) & ~7u;
        memset(text + pos, 0, aligned - pos);
        vm->nursery_ptr = off + 16u + aligned;
        *out_ret = PTAG_STRING | off;
        SAVE_BUDGET(); return DISPATCH_OK;
    }
interpolation_miss: ;
",
    );
    Some(())
}
