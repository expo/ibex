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
