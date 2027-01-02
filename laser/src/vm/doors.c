/* What s/iter.lsr can't say itself: what lies outside of the heap, the names that compiled programs call, and the table of
   the functions that programs see. */
#include "vm.h"
/* The numbers that C has as well stand in s/world.lsr, and world_check.c looks whether they are still the same. These are places within a record of iter.lsr. */
_Static_assert(offsetof(struct World, begun) + W_AT == S_WAYS + S_STARTED && offsetof(struct World, above) + W_AT == S_WAYS + S_ABOVE && offsetof(struct World, it_gave) + W_AT == S_NOTES + 8 && offsetof(struct World, newt) == 48
  && offsetof(struct GState, pad) == 36 && sizeof(struct Kind) == sizeof(S_Kind), "iter.lsr knows these places");

#define D __attribute__((visibility("hidden")))
D u64 c_made_at(const S_Cage *m, u32 at) { return at ? (u64)&P.made[at] : 0; }
D u32 c_site(const S_Cage *m, u32 site, u32 *pc) { *pc = P.sites[site].pc; return P.sites[site].ret; }
D bool c_tell(S_Cage *m, u64 f, u64 x, u64 to) { return ((bool (*)(u64, void *))f)(x, (void *)to); }
D bool c_q_call(S_Cage *m, u64 f, u64 self, u32 n, u32 a, u32 site, u32 made, u64 *x) { return q_call(f, self, n, (u64 *)(H + a), site, made, x); }

/* Compiled programs were made with these. */
bool q_arr_spread(u64 v, u32 made, u64 *x) { return s_q_arr_spread(CAGE, v, made, x); }
bool q_take(u64 v, u32 most, u64 *x) { *x = v; return s_q_take(CAGE, v, most); }
bool q_spread(u64 f, u64 self, u32 n, const u64 *a, u64 l, u32 site, u32 made, u64 *x) { return s_q_spread(CAGE, f, self, a, n, l, site, made, x); }
bool q_new(u64 f, u32 n, const u64 *a, u32 site, u32 made, u64 *x) { return s_q_new(CAGE, f, a, n, site, made, x); }
bool q_open(u64 v, u64 *x) { return s_q_open(CAGE, v, x); }
bool q_over(u64 v, u64 *x) { return s_q_over(CAGE, v, x); }
bool q_pairs(u64 v, u64 *x) { *x = VBOOL(s_plain_pairs(CAGE, v)); return true; }
bool q_codes(u64 a, u64 *x) { return s_q_codes(CAGE, a, x); }
bool q_close(u64 t, bool quiet, u32 site, u64 *x) { return s_q_close(CAGE, t, quiet, site, x); }
bool q_step(u64 t, u64 at, u32 site, u64 *x) { return s_q_step(CAGE, t, at, site, x); }
bool q_more(u64 t, u64 at, u64 *x) { return s_q_more(CAGE, t, at, x); }
bool q_at(u64 t, u64 at, u32 made, u64 *x) { return s_q_at(CAGE, t, at, made, x); }
bool q_next(u64 t, u64 at, u64 *x) { return s_q_next(CAGE, t, at, x); }
u64 pair(u64 x, u64 y, Mk m) { return s_pair(CAGE, x, y, (u64)m); }

/* ---- what programs see */
#define DO(name, y) static JS(name) { return y; }
#define NEXT(name, by) DO(name, s_next(CAGE, self, by, (u64)m))
NEXT(arrayit_next, S_BY_LIST) NEXT(stringit_next, S_BY_TEXT) NEXT(mapit_next, S_BY_MAP) NEXT(setit_next, S_BY_SET) NEXT(both_next, S_BY_BOTH)
DO(gen_next, s_gen(CAGE, self, ARG(0), GO_NEXT, (u64)m)) DO(gen_return, s_gen(CAGE, self, ARG(0), GO_RETURN, (u64)m)) DO(gen_throw, s_gen(CAGE, self, ARG(0), GO_THROW, (u64)m))
DO(iter_self, self)
DO(iter_each, s_over(CAGE, self, ARG(0), S_EACH, UNDEFV)) DO(iter_some, s_over(CAGE, self, ARG(0), S_SOME, VBOOL(0))) DO(iter_every, s_over(CAGE, self, ARG(0), S_EVERY, VBOOL(1)))
DO(iter_find, s_over(CAGE, self, ARG(0), S_FIND, UNDEFV)) DO(iter_reduce, s_over(CAGE, self, ARG(0), S_REDUCE, n < 2 ? HOLE : a[1])) DO(iter_array, as_made(s_to_array(CAGE, self), m))
DO(iter_map, s_with(CAGE, self, ARG(0), S_MAP_)) DO(iter_filter, s_with(CAGE, self, ARG(0), S_FILTER)) DO(iter_flat, s_with(CAGE, self, ARG(0), S_FLAT))
DO(iter_take, s_count(CAGE, self, ARG(0), S_TAKE)) DO(iter_drop, s_count(CAGE, self, ARG(0), S_DROP))
DO(helper_next, s_help_next(CAGE, self, (u64)m)) DO(helper_return, s_help_return(CAGE, self, (u64)m)) DO(wrap_next, s_wrap_next(CAGE, self)) DO(wrap_return, s_wrap_return(CAGE, self, (u64)m))
DO(iter_from, s_from(CAGE, ARG(0))) DO(weird_get, s_weird_get(CAGE)) DO(weird_set, s_weird_set(CAGE, self, ARG(0))) DO(c_iterator, s_new_iterator(CAGE))
const struct Def BOTH_NEXT = { "next", both_next, 0 };

static void weird(u64 key, u64 v) {
  static const struct Def of[2][2] = { { { "constructor", weird_get, 0, D_GET }, { "constructor", weird_set, 1, D_SET } }, { { "@@toStringTag", weird_get, 0, D_GET }, { "@@toStringTag", weird_set, 1, D_SET } } };
  const struct Def *d = of[key != TV(constructor)]; u32 a = nat(d, v), b = nat(d + 1, key); d_put(extras(IP(I_ITERATOR)), key | FL(F_HID | F_ACC), REF(pair_new(REF(a), REF(b))));
}
/* One of ours says so itself. `at`: where the world knows it, or 0. */
static void ours(u32 proto, u64 key, u32 by, u32 at) { u32 f = (u32)get(REF(IP(proto)), key); NAT(f)->pad = by; if (at) W.i[at] = f; }
void init_iter(void) {
  static const struct Def it[] = {
    { "@@iterator", iter_self, 0 }, { "forEach", iter_each, 1 }, { "some", iter_some, 1 }, { "every", iter_every, 1 }, { "find", iter_find, 1 }, { "reduce", iter_reduce, 1 }, { "toArray", iter_array, 0 },
    { "map", iter_map, 1 }, { "filter", iter_filter, 1 }, { "flatMap", iter_flat, 1 }, { "take", iter_take, 1 }, { "drop", iter_drop, 1 } };
  static const struct Def ait[] = { { "next", arrayit_next, 0 } }, mit[] = { { "next", mapit_next, 0 } }, sit[] = { { "next", setit_next, 0 } }, tit[] = { { "next", stringit_next, 0 } }, wit[] = { { "next", helper_next, 0 }, { "return", helper_return, 0 } }, vit[] = { { "next", wrap_next, 0 }, { "return", wrap_return, 0 } };
  static const struct Def gen[] = { { "next", gen_next, 1 }, { "return", gen_return, 1 }, { "throw", gen_throw, 1 } }, self[] = { { "@@asyncIterator", iter_self, 0 } };
  static const struct Def c = { "Iterator", c_iterator, 0, D_CTOR }, from[] = { { "from", iter_from, 1 } };
  DEFS(IP(I_ITERATOR), it); DEFS(IP(I_ARRAYIT), ait); DEFS(IP(I_MAPIT), mit); DEFS(IP(I_SETIT), sit); DEFS(IP(I_STRINGIT), tit); DEFS(IP(I_WRAPIT), wit); DEFS(IP(I_WRAPVALID), vit); DEFS(IP(I_GENERATOR), gen); DEFS(IP(I_ASYNCITERATOR), self);
  u32 ci = ctor(&c, IP(I_ITERATOR)); DEFS(ci, from); weird(TV(constructor), REF(ci)); weird(SYM(SY_TOSTRINGTAG), REF(word("Iterator")));
  static const struct { u8 at; const char *tag; } t[] = { { I_ARRAYIT, "Array Iterator" }, { I_MAPIT, "Map Iterator" }, { I_SETIT, "Set Iterator" }, { I_STRINGIT, "String Iterator" }, { I_WRAPIT, "Iterator Helper" }, { I_GENERATOR, "Generator" } };
  for (u32 i = 0; i < sizeof t / sizeof *t; i++) constant(IP(t[i].at), "@@toStringTag", REF(word(t[i].tag)), F_RO | F_HID);
  ours(I_ITERATOR, SYM(SY_ITERATOR), S_BY_SELF, I_FSELF); ours(I_ARRAYIT, TV(next), S_BY_LIST, I_FARRAYNEXT); ours(I_STRINGIT, TV(next), S_BY_TEXT, I_FSTRINGNEXT); ours(I_MAPIT, TV(next), S_BY_MAP, I_FMAPNEXT); ours(I_SETIT, TV(next), S_BY_SET, I_FSETNEXT);
  ours(I_GENERATOR, TV(next), S_BY_GEN, I_FGENNEXT); ours(I_GENERATOR, TV(return), S_BY_RETURN, 0); ours(I_WRAPIT, TV(next), S_BY_HELP, 0); ours(I_WRAPIT, TV(return), S_BY_SHUT, 0);
  // What `next` gives has one form in a program without compiled code.
  W.it_form = s_form_result(CAGE);
}
