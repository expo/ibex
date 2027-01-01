/* Whether something is a text that is there from the start, `b`. What is there as well is only the same if it is the
   very same one, so that most comparisons need no memory. */
FN __attribute__((noinline)) bool is_text_of(u32 a, u32 b) { return HDR(a) < 2 && str_eq(a, b); }
ALWAYS bool text_is(u32 a, u32 b) { return a == b || (UNLIKELY(a >= IMAGE) && is_text_of(a, b)); }
ALWAYS bool ref_is(u32 a, u32 b) { return a == b || (UNLIKELY(a >= IMAGE) && is_text_of(a, b)); }
ALWAYS bool val_is(u64 a, u32 b) { return a == (TAGR | b) || (UNLIKELY(a >= (TAGR | IMAGE)) && a < TAGB && is_text_of((u32)a, b)); }
