/* Going on where compiled code had to stop, for what is more than one step: methods that call a function for each
   element, sorting, and going over things. */
#include "vm.h"
#include "with.h"

static void begin(void) { if (!W.begun) realm(); }
/* What compiled code throws itself, with the line that it knows. The interpreter would say the same. */
void no_prop(int line, u64 v, u64 key, int set) {
  char b[100]; msg_name(isnum(key) ? key_of(key) : key, b, 80);
  throws("TypeError: Cannot %s properties of %s (%s '%s')", set ? "set" : "read", v == NULLV ? "null" : "undefined", set ? "setting" : "reading", b); X.line = line;
}
void no_call(int line, u64 v) { throws("TypeError: %s is not a function", kind_of(v)); X.line = line; }
u64 opened(u64 v, int what, u32 data, i64 pos) {
  u32 r = body(v); if (!r) return v;
  u8 w = WHAT(r);
  return w == K_MAP || w == K_SET ? REF(it_new(what >= 0 ? (u32)what : w == K_MAP ? 2 : 0, r, data, pos)) : v;
}
u64 left_of(u64 v, i64 from) {
  begin();
  u32 l = list_new(8), r = (u32)v;
  if (HDR(r) < 2) return REF(list_of(REF(str_sub(r, from, LEN(r))), NULL));
  for (i64 i = from; i < a_len(r); i++) { u64 x = a_get(r, i); if (x == HOLE) return REF(list_on(v, l, i)); push_v(l, x); }
  return REF(l);
}
u64 left_in(u32 map, int what, u32 data, i64 pos) { begin(); return REF(list_of(REF(it_new((u32)what, map, data, pos)), NULL)); }
u64 blanks(i64 n) { u32 l = list_new(n > 0 ? n : 0); for (i64 i = 0; i < n; i++) push_v(l, UNDEFV); return REF(l); }

/* Adds to a list that nothing else can see yet. */
static void add_to(u32 r, u64 x) { r = rbody(r); if (KIND(r)->mine && !fits_put(KIND(r), x, KIND(r)->fit)) r = loosen_new(r); a_push(r, x); }
/* What the answer y for the element x at place i means. True if that was all. */
static bool took(int what, u64 *r, u64 x, i64 i, u64 y) {
  switch (what) {
    case O_MAP: add_to((u32)*r, y); return false;
    case O_FILTER: if (truthy(y)) add_to((u32)*r, x); return false;
    case O_REDUCE: *r = y; return false;
    case O_SOME: if (!truthy(y)) return false; *r = VBOOL(1); return true;
    case O_EVERY: if (truthy(y)) return false; *r = VBOOL(0); return true;
    case O_FIND: if (!truthy(y)) return false; *r = x; return true;
    case O_FINDINDEX: if (!truthy(y)) return false; *r = NUMV(i); return true;
    case O_FLATMAP: { u32 b = body(y); if (b && is_arr(b)) for (i64 j = 0; j < a_len(b); j++) { u64 z = a_get(b, j); if (z != HOLE) add_to((u32)*r, z); } else add_to((u32)*r, y); return false; }
  }
  return false;
}
u64 over_on(int what, u64 l, u64 f, u64 t, u64 r, i64 i, i64 n, u64 x, u64 y) {
  begin();
  if (took(what, &r, x, i, y)) return r;
  u64 *v = X.vsp; KEEP(r); KEEP(l); KEEP(f); KEEP(t);
  u64 *b = X.vsp; u32 k = what == O_REDUCE;
  for (int j = 0; j < 5; j++) KEEP(UNDEFV);
  for (i++; i < n; i++) {
    x = i < a_len(body(l)) ? a_get(body(l), i) : HOLE;
    if (x == HOLE) { if (what == O_MAP) add_to((u32)v[0], x); if (what != O_FIND && what != O_FINDINDEX) continue; x = UNDEFV; }
    b[4] = x; b[0] = v[0]; b[k] = x; b[k + 1] = NUMV(i); b[k + 2] = l;
    y = call(f, t, 3 + k, b, NULL);
    if (X.unwind || took(what, v, b[4], i, y)) break;
  }
  r = v[0]; X.vsp = v;
  return X.unwind ? UNDEFV : r;
}
/* Puts what the function made into an array or a typed array, which nothing else can see yet either. */
static void put_in(u32 r, i64 i, u64 y) {
  if (WHAT(rbody(r)) != K_TA) { add_to(r, y); return; }
  y = num(y); r = rbody(r); if (!X.unwind && i < LEN(r)) ta_to(KIND(r)->sub, TA(r)->data, i, y);
}
u64 from_on(u64 r, u64 f, u64 t, i64 i, u64 rest, u64 y) {
  u64 *v = X.vsp; KEEP(r); KEEP(f); KEEP(t); KEEP(rest);
  u64 *b = X.vsp; KEEP(y); KEEP(UNDEFV);
  put_in((u32)r, i++, y);
  for (i64 j = 0; j < LEN((u32)rest) && !X.unwind; j++, i++) { b[0] = a_get((u32)rest, j); b[1] = NUMV(i); y = b[0] = call(f, t, 2, b, NULL); if (!X.unwind) put_in((u32)r, i, y); }
  X.vsp = v;
  return X.unwind ? UNDEFV : r;
}
f64 compared(void) { if (X.unwind != 3) return 0; X.unwind = 0; u64 r = num(X.result); return X.unwind ? 0 : dbl(r); }
f64 compare(u64 f, u64 a, u64 b) { u64 r = call_c(f, UNDEFV, 2, (u64[]){ a, b }); if (!X.unwind) r = num(r); return X.unwind ? 0 : dbl(r); }
