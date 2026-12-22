//! @ref LLP 0037.000#171 — specialize only the expansion of the
//! loaded word. The storage and property checks are independent.
use super::EmitCtx;
use crate::pgo_feedback::ValueFeedback as V;

pub(crate) fn reader(ctx: &EmitCtx<'_>, i: usize) -> &'static str {
    let Some(hint) = ctx
        .feedback
        .and_then(|fb| fb.values.get(&(ctx.fa.fn_id, ctx.fa.insts[i].pc as u32)))
    else {
        return "unpack_sv";
    };
    if hint.hits < 10_000
        || !matches!(
            std::env::var("IBEX_AOT_IBEX4_WORDS").as_deref(),
            Ok("classes" | "check-classes")
        )
    {
        return "unpack_sv";
    }
    match hint.result {
        v if v != 0 && v & !(V::OBJECT | V::PLAIN | V::ARRAY | V::TYPED) == 0 => {
            "ib4_unpack_object"
        }
        V::STRING => "ib4_unpack_text",
        V::SMI => "ib4_unpack_integer",
        V::BOOL => "ib4_unpack_flag",
        V::CELL => "ib4_unpack_cell",
        V::UNDEFINED => "ib4_unpack_missing",
        V::NULL => "ib4_unpack_null",
        _ => "unpack_sv",
    }
}

pub(super) fn emit(out: &mut String) {
    match std::env::var("IBEX_AOT_IBEX4_WORDS").as_deref() {
        Ok("check-classes") => out.push_str("#define IB4_CHECK_WORD 1\n"),
        Ok("classes") => (),
        _ => return,
    }
    out.push_str(
        r#"
IBEX_ALWAYS_INLINE uint64_t ib4_word(const uint8_t *c,uint32_t w,int hit,uint64_t value) {
    if (__builtin_expect(!hit,0)) return ibex_aot_ool_unpack_sv(c,w);
#ifdef IB4_CHECK_WORD
    if (value != ibex_aot_ool_unpack_sv(c,w)) __builtin_trap();
#endif
    return value;
}
#define IB4_VALUE(name,when,val) \
IBEX_ALWAYS_INLINE uint64_t ib4_unpack_##name(const uint8_t *c,uint32_t w) { \
    return ib4_word(c,w,(when),(val)); \
}
IB4_VALUE(object,(w&STAG_MASK)==STAG_OBJECT,PTAG_OBJECT|w)
IB4_VALUE(text,(w&STAG_MASK)==STAG_STRING,PTAG_STRING|(w&~STAG_MASK))
IB4_VALUE(cell,(w&STAG_MASK)==STAG_CELL,PTAG_CELL|(w&~STAG_MASK))
IB4_VALUE(integer,(w&STAG_MASK)==STAG_SMI,f64_to_u64((double)((int32_t)w>>3)))
IB4_VALUE(flag,w==SV_TRUE || w==SV_FALSE,ETAG_BOOL|(w==SV_TRUE))
IB4_VALUE(missing,w==SV_UNDEFINED,ETAG_UNDEFINED)
IB4_VALUE(null,w==SV_NULL,ETAG_NULL)
#undef IB4_VALUE
"#,
    );
}

// @ref LLP 0037.000#233 — the miss edge is a logical frame before
// GetById. No derived value survives a failed guard.
pub(crate) fn guarded(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    i: usize,
    obj: u8,
    ic: u8,
    dst: u8,
) -> bool {
    use std::fmt::Write;
    let pc = ctx.fa.insts[i].pc;
    let Some(hint) = ctx
        .feedback
        .and_then(|fb| fb.values.get(&(ctx.fa.fn_id, pc as u32)))
    else {
        return false;
    };
    if hint.hits < 2048 || hint.first != V::PLAIN {
        return false;
    }
    if std::env::var("IBEX_AOT_IBEX4_GUARDS").as_deref() != Ok("straight") {
        return false;
    }
    // No path through this guard can observe an absent slot as a value.
    // Check the current capacity even when the shape matches training.
    let (guard, expand) = match hint.result {
        v if v != 0 && v & !(V::OBJECT | V::PLAIN | V::ARRAY | V::TYPED) == 0 => (
            "(_w & STAG_MASK) == STAG_OBJECT",
            "_value = PTAG_OBJECT | _w;",
        ),
        V::STRING => (
            "(_w & STAG_MASK) == STAG_STRING",
            "_value = PTAG_STRING | (_w & ~STAG_MASK);",
        ),
        V::BOOL => (
            "_w == SV_TRUE || _w == SV_FALSE",
            "_value = ETAG_BOOL | (_w == SV_TRUE);",
        ),
        V::UNDEFINED => ("_w == SV_UNDEFINED", "_value = ETAG_UNDEFINED;"),
        V::NULL => ("_w == SV_NULL", "_value = ETAG_NULL;"),
        V::SMI => (
            "(_w & STAG_MASK) == STAG_SMI",
            "_value = f64_to_u64((double)((int32_t)_w >> 3));",
        ),
        v if v & V::NUMBER != 0 && v & !(V::SMI | V::NUMBER) == 0 => (
            "(_w & STAG_MASK) == STAG_SMI || (_w & STAG_MASK) == STAG_BOXED_DOUBLE",
            "if ((_w & STAG_MASK) == STAG_SMI) _value = f64_to_u64((double)((int32_t)_w >> 3)); else memcpy(&_value, cage + (_w & ~STAG_MASK) + OFF_BD_VALUE, 8);",
        ),
        _ => return false,
    };
    let _ = writeln!(
        out,
        "    {{ /* guarded own read */
        if (__builtin_expect((r{obj} & PTAG_MASK) != PTAG_OBJECT, 0)) goto ib4_get_miss_{i};
        uint8_t *_base = cage + (uint32_t)r{obj};
        const PicEntry *_entry = &ics[{ic}].entries[0];
        uint64_t _header, _value;
        memcpy(&_header, _base, 8);
        if (__builtin_expect((uint8_t)_header != CELL_OBJECT ||
            (uint32_t)(_header >> 32) != _entry->shape_id, 0)) goto ib4_get_miss_{i};
        uint32_t _w, _slot = _entry->slot;
        if (__builtin_expect((uint8_t)_entry->kind_epoch != PIC_OWN_INLINE ||
            _slot >= (uint16_t)(_header >> 16), 0)) goto ib4_get_miss_{i};
        memcpy(&_w, _base + OFF_OBJ_SLOTS + (size_t)_slot * 4u, 4);
        if (__builtin_expect(!({guard}), 0)) goto ib4_get_miss_{i};
        {expand}"
    );
    if let Some(crate::emit_ic::CseRole::Producer(slot)) = ctx.cse.roles[i] {
        let _ = writeln!(
            out,
            "        _cse_o_{slot} = _base; _cse_hdr_{slot} = _header;"
        );
    }
    // Until all checks finish, dst can still be the live receiver.
    let _ = writeln!(
        out,
        "        r{dst} = _value; goto ib4_get_done_{i};
        ib4_get_miss_{i}:;"
    );
    ctx.spill(out, ctx.fa.live_in[i], pc);
    crate::lazy_captures::store_all(out, ctx.fa, ctx.lazy);
    let _ = writeln!(
        out,
        "        return ibex_aot_finish_interpreted(vm, out_ret);
        ib4_get_done_{i}:; }}"
    );
    true
}
