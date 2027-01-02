/* Array: s/arrays.lsr does the work. Here are the doors, the table of what programs see, and the two questions that only C can answer, since a function of C is
   nothing that Laser S can compare. */
#include "vm.h"
#include "doors.h"

/* ToObject. What it makes of a number or a text is new, and stays on the stack of values until whoever calls the function takes it off, as for `args_in`. */
#define ON ({ u64 o_ = self; if (UNLIKELY(!is_object(o_))) { o_ = to_obj(o_); FAIL; KEEP(o_); } o_; })
/* What gets its arguments in registers, and what takes any number of them. T: also for typed arrays, which call `ar_…` with their own elements in mind. */
#define GO(name, call, ...) static JS(la_##name) { return s_ar_##call(CAGE, ON, ##__VA_ARGS__); }
#define T(name, call, ...) JS(ar_##name) { enum { typed = 1 }; return s_ar_##call(CAGE, self, ##__VA_ARGS__); } static JS(la_##name) { enum { typed = 0 }; return s_ar_##call(CAGE, ON, ##__VA_ARGS__); }
#define MANY(name, ...) static JS(la_##name) { u32 at_ = args_in(n, a); FAIL; return s_ar_##name(CAGE, ON, at_, n, ##__VA_ARGS__); }
#define OVER(what) ARG(0), ARG(1), what, typed, (u64)m
#define MORE(i) (n > i ? a[i] : HOLE)
MANY(push) MANY(unshift) MANY(splice, (u64)m) MANY(concat, (u64)m) MANY(tospliced, (u64)m)
GO(pop, pop) GO(shift, shift) GO(slice, slice, ARG(0), ARG(1), (u64)m) GO(reverse, reverse) GO(fill, fill, ARG(0), ARG(1), ARG(2)) GO(within, within, ARG(0), ARG(1), ARG(2))
GO(flat, flat, ARG(0), (u64)m) GO(flatmap, flatmap, ARG(0), ARG(1), (u64)m) GO(sort, sort, ARG(0)) GO(tosorted, tosorted, ARG(0), (u64)m) GO(toreversed, toreversed, (u64)m) GO(string, string)
T(indexof, find, ARG(0), MORE(1), 0, typed) T(lastindexof, find, ARG(0), MORE(1), 1, typed) T(includes, find, ARG(0), MORE(1), 2, typed) T(at, at, ARG(0), typed) T(join, join, ARG(0), typed) T(locale, locale, typed)
T(each, over, OVER(0)) T(some, over, OVER(3)) T(every, over, OVER(4)) T(find, over, OVER(5)) T(findindex, over, OVER(6)) T(findlast, over, OVER(7)) T(findlastindex, over, OVER(8))
GO(map, over, ARG(0), ARG(1), 1, false, (u64)m) GO(filter, over, ARG(0), ARG(1), 2, false, (u64)m)
T(reduce, reduce, ARG(0), MORE(1), false, typed) T(reduceright, reduce, ARG(0), MORE(1), true, typed) T(keys, walk, 0) T(values, walk, 1) T(entries, walk, 2)
static JS(la_with) { u64 b[2] = { ARG(0), ARG(1) }; u32 at_ = args_in(2, b); FAIL; return s_ar_with(CAGE, ON, at_, (u64)m); }
static JS(la_of) { u32 at_ = args_in(n, a); FAIL; return s_ar_of(CAGE, self, at_, n, (u64)m); }
static JS(la_from) { return s_ar_from(CAGE, self, ARG(0), ARG(1), ARG(2), (u64)m); }
static JS(la_isarray) { return VBOOL(s_is_list(CAGE, ARG(0))); }
static JS(la_species) { return self; }
static JS(c_array) { u32 at_ = args_in(n, a); FAIL; return s_new_array(CAGE, at_, n, (u64)m); }

static bool is_native(u64 f, NatFn fn) { if (!is_object(f)) return false; u32 r = body(f); return r && WHAT(r) == K_NATIVE && NAT(r)->def->fn == fn; }
/* 1: a method makes an ordinary list out of an ordinary one. 2: nothing above such a list says how `concat` takes it. The answer holds as long as W.epoch stays. */
u32 arrays_usual(const S_Cage *c) {
  struct Prop p, q; u32 a = rbody(IP(I_ARRAY)); as_proto(a); as_proto(IP(I_CARRAY)); as_proto(IP(I_OBJECT));
  bool made = own(a, TV(constructor), &p) && !(p.flags & F_ACC) && p.val == REF(IP(I_CARRAY)) && own(rbody(IP(I_CARRAY)), SYM(SY_SPECIES), &q) && q.flags & F_ACC && q.get && is_native(REF(q.get), la_species);
  return made | (!own(a, SYM(SY_SPREADABLE), &p) && proto_of(a) == rbody(IP(I_OBJECT)) && !own(rbody(IP(I_OBJECT)), SYM(SY_SPREADABLE), &p)) << 1;
}

/* What C asks for, and compiled programs. */
i64 len_of(u64 v) { return s_len_of(CAGE, v); }
u64 at(u64 v, i64 i) { return s_get_at(CAGE, v, i); }
bool is_list(u64 v) { return s_is_list(CAGE, v); }
u32 join(u64 o, i64 len, u32 sep) { return s_join(CAGE, o, len, sep); }
/* What is at `p` can be memory of C. */
void sorted_back(u32 r, u32 h, const void *p, i64 n, i64 all) {
  if (!W.begun) realm();
  u8 m = KT[h].mem; u64 size = (u64)n * MSIZE[m]; u32 q = raw(UP8(size)); if (X.unwind) return;
  memcpy(H + q, p, size); s_sorted_back(CAGE, r, q, m, (u32)n, all);
}
/* `slice.call(arguments, k)` without an `arguments`: -1 if that isn't the built-in `slice`, and otherwise where it starts. */
static i64 cut_from(u64 call, u64 f, u64 k, bool has) { return !W.begun || !KNOWN(call, I_FCALL) || !is_native(f, la_slice) ? -1 : !has ? 0 : isnum(k) ? idx(dbl(k)) : -1; }
u64 args_cut(u64 call, u64 f, u64 k, u32 count, bool has, u32 n, const u64 *p, u32 kind) {
  i64 from = cut_from(call, f, k, has); u64 *v = X.vsp; u32 at_ = args_in(n + 1, p); FAIL;
  u64 x = from >= 0 ? REF(as_kind(s_cut_at(CAGE, from, count, at_, n), kind)) : s_cut_slowly(CAGE, call, f, k, count, has, at_, n); X.vsp = v; return x;
}
bool q_cut(u64 call, u64 f, u64 k, u64 count, bool has, u32 n, const u64 *p, u32 made, u64 *x) {
  i64 from = X.broken ? -1 : cut_from(call, f, k, has); if (from < 0) return false;
  *x = args_cut(call, f, k, (u32)dbl(count), has, n, p, made ? P.made[made].arr : 0); return true;
}

void init_array(void) {
  static const struct Def c = { "Array", c_array, 1, D_CTOR }, s[] = { { "from", la_from, 1 }, { "isArray", la_isarray, 1, D_FN, Q_ANY, NF_ISARRAY }, { "of", la_of, 0 }, { "@@species", la_species, 0, D_GET } }, p[] = {
    { "at", la_at, 1, D_FN, Q_INDEX }, { "concat", la_concat, 1 }, { "copyWithin", la_within, 2 }, { "entries", la_entries, 0 }, { "every", la_every, 1 }, { "fill", la_fill, 1 }, { "filter", la_filter, 1 }, { "find", la_find, 1 }, { "findIndex", la_findindex, 1 },
    { "findLast", la_findlast, 1 }, { "findLastIndex", la_findlastindex, 1 }, { "flat", la_flat, 0 }, { "flatMap", la_flatmap, 1 }, { "forEach", la_each, 1 }, { "includes", la_includes, 1 }, { "indexOf", la_indexof, 1 }, { "join", la_join, 1 },
    { "keys", la_keys, 0 }, { "lastIndexOf", la_lastindexof, 1 }, { "map", la_map, 1 }, { "pop", la_pop, 0, D_FN, Q_PLAIN, NF_POP }, { "push", la_push, 1, D_FN, Q_PLAIN, NF_PUSH }, { "reduce", la_reduce, 1 }, { "reduceRight", la_reduceright, 1 }, { "reverse", la_reverse, 0 },
    { "shift", la_shift, 0 }, { "slice", la_slice, 2 }, { "some", la_some, 1 }, { "sort", la_sort, 1 }, { "splice", la_splice, 2 }, { "toLocaleString", la_locale, 0 }, { "toReversed", la_toreversed, 0 }, { "toSorted", la_tosorted, 1 },
    { "toSpliced", la_tospliced, 2 }, { "toString", la_string, 0 }, { "unshift", la_unshift, 1 }, { "values", la_values, 0 }, { "with", la_with, 2 } };
#define KNOW(at, name) W.i[at] = (u32)get(REF(IP(I_ARRAY)), REF(word(name)));
  u32 r = ctor(&c, IP(I_ARRAY)); W.i[I_CARRAY] = r; DEFS(r, s); W.i[I_FISARRAY] = (u32)get(REF(r), REF(word("isArray"))); DEFS(IP(I_ARRAY), p);
  KNOW(I_FPUSH, "push") KNOW(I_FAT, "at") KNOW(I_FPOP, "pop") KNOW(I_FARRAYVALUES, "values") KNOW(I_FARRAYENTRIES, "entries") constant(IP(I_ARRAY), "@@iterator", REF(IP(I_FARRAYVALUES)), F_HID);
  static const char *const un[] = { "at", "copyWithin", "entries", "fill", "find", "findIndex", "findLast", "findLastIndex", "flat", "flatMap", "includes", "keys", "toReversed", "toSorted", "toSpliced", "values" };
  u32 d = obj_new(G_OBJ, 0, 16); for (u32 i = 0; i < 16; i++) d_add(d, REF(word(un[i])), VBOOL(1));
  constant(IP(I_ARRAY), "@@unscopables", REF(d), F_RO | F_HID);
}
