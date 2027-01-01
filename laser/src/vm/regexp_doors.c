/* RegExp for programs, and what s/regex*.lsr needs of C: the system's Unicode library, functions that are known by
   where they are, and the names that compiled programs have for the matcher. */
#include "vm.h"
#include "doors.h"

/* ---- what programs call */

#define SELF(name) static JS(name) { return s_##name(CAGE, self); }
#define FLAG(c) static JS(re_##c) { return s_re_flag(CAGE, self, #c[0]); }
DOOR(re_exec) DOOR(re_test) DOOR(re_match) DOOR(re_matchall) DOOR(re_replace) DOOR(re_search) DOOR(re_split) DOOR(re_compile) DOOR(re_next)
SELF(re_source) SELF(re_flags) SELF(re_string) FLAG(d) FLAG(g) FLAG(i) FLAG(m) FLAG(s) FLAG(u) FLAG(v) FLAG(y)
static JS(re_escape) { return s_re_escape(CAGE, ARG(0)); }
static JS(re_species) { return self; }
static JS(c_regexp) { bool called = W.newt == UNDEFV; return s_c_regexp(CAGE, ARG(0), ARG(1), called ? REF(W.fn == rbody(IP(I_CREGEXP)) ? IP(I_CREGEXP) : W.fn) : W.newt, called); }
static const struct Def CTOR = { "RegExp", c_regexp, 2, D_CTOR }, OWN[] = { { "escape", re_escape, 1 }, { "@@species", re_species, 0, D_GET } }, NEXT[] = { { "next", re_next, 0 } },
  PROTO_[] = { { "exec", re_exec, 1, D_FN, Q_EXEC }, { "dotAll", re_s, 0, D_GET }, { "flags", re_flags, 0, D_GET }, { "global", re_g, 0, D_GET }, { "hasIndices", re_d, 0, D_GET }, { "ignoreCase", re_i, 0, D_GET }, { "multiline", re_m, 0, D_GET },
    { "sticky", re_y, 0, D_GET }, { "unicode", re_u, 0, D_GET }, { "unicodeSets", re_v, 0, D_GET }, { "source", re_source, 0, D_GET }, { "compile", re_compile, 2 }, { "toString", re_string, 0 }, { "test", re_test, 1 },
    { "@@match", re_match, 1 }, { "@@matchAll", re_matchall, 1 }, { "@@replace", re_replace, 2 }, { "@@search", re_search, 1 }, { "@@split", re_split, 2 } };
void init_regexp(void) {
  u32 r = ctor(&CTOR, IP(I_REGEXP)); W.i[I_CREGEXP] = r; DEFS(r, OWN); DEFS(IP(I_REGEXP), PROTO_); W.i[I_FEXEC] = (u32)get(REF(IP(I_REGEXP)), TV(exec)); W.i[I_FTEST] = (u32)get(REF(IP(I_REGEXP)), REF(word("test")));
  DEFS(IP(I_REGEXPIT), NEXT); constant(IP(I_REGEXPIT), "@@toStringTag", REF(word("RegExp String Iterator")), F_RO | F_HID);
}
/* Whether a property is still the function of C that was there from the start, and still a getter or not. */
static bool still(u32 o, u64 key, NatFn fn, bool get) { struct Prop p; if (!own(rbody(o), key, &p) || !(p.flags & F_ACC) == get) return false; u64 f = get ? REF(p.get) : p.val; return is_object(f) && WHAT(rbody((u32)f)) == K_NATIVE && NAT(rbody((u32)f))->def->fn == fn; }
u32 rx_intact(const S_Cage *m) {
  u32 o = IP(I_REGEXP), ok = 63; struct Prop p; for (u32 i = 0; i < 10; i++) if (!still(o, REF(word(PROTO_[i].name)), PROTO_[i].fn, PROTO_[i].what == D_GET)) ok &= ~1u;
  if (!own(rbody(o), TV(constructor), &p) || p.flags & F_ACC || p.val != REF(IP(I_CREGEXP)) || !still(IP(I_CREGEXP), SYM(SY_SPECIES), re_species, true)) ok &= ~2u;
  if (!still(o, SYM(SY_MATCH), re_match, false)) ok &= ~4u; if (!still(o, SYM(SY_REPLACE), re_replace, false)) ok &= ~8u; if (!still(o, SYM(SY_SEARCH), re_search, false)) ok &= ~16u; if (!still(o, SYM(SY_SPLIT), re_split, false)) ok &= ~32u;
  return ok;
}

/* ---- names that other files and compiled programs have */

struct Bt *BT; u32 BTN;
__attribute__((noinline)) void bt_grow(void) { BTN = BTN ? BTN * 2 : 4096; if (BTN > 1u << 27) no_memory(); BT = realloc(BT, BTN * sizeof *BT); }
/* The same with a limit, where a program can catch the error. It also needs some memory to go on after that. Those that are compiled already call the one above. */
bool bt_more(void) {
  u64 more = (BTN ? BTN : 4096) * sizeof *BT; if (BTN >= 1u << 25 || X.hw + X.side + more + (more < X.cap / 8 ? more : X.cap / 8) > X.cap) { throws("RangeError: Maximum call stack size exceeded"); return false; } 
  bt_grow(); u64 left = (X.cap - X.hw - X.side) / 2; if (X.limit > left) X.limit = left; return true;
}
bool rx_over(void) { if (refuel()) return false; leave(line_at(X.pc), over_why()); return true; }
i32 rx_next(const u8 *sets, const u8 *t, i32 pos, i32 n) { return (i32)s_rx_next((const void *)sets, CAGE, (u32)(t - H), (u32)pos, (u32)n); }
bool rx_in(const u32 *r, u32 n, u32 c) { return s_rx_in(r, n * 2, c); }
i32 rx_lit0(const u8 *t, i32 n, i32 from, const u8 *l, i32 k) { return (i32)s_rx_lit0(CAGE, (u32)(t - H), (u32)n, (u32)from, l, (u32)k); }
i32 rx_lit1(const u16 *t, i32 n, i32 from, const u16 *l, i32 k) { return (i32)s_rx_lit1(CAGE, (u32)((const u8 *)t - H), (u32)n, (u32)from, l, (u32)k); }
bool same_letter(u32 a, u32 b, bool u) { return s_same_letter(CAGE, a, b, u); }
bool rx_direct(u64 v, u32 sym, u32 n, u64 s, u64 x, u64 *out) { return s_rx_direct(CAGE, v, sym, s, n > 1 ? x : UNDEFV, out); }
bool q_exec(u64 self, u64 s, u64 *y) { return s_q_exec(CAGE, self, s, y); }
bool q_test(u64 self, u64 s, u64 *y) { return s_q_test(CAGE, self, s, y); }
/* For an expression of the program, which the compiler has seen: that one is compiled when it is used. */
u32 re_new(u32 src, u32 flags, u32 proto) { return s_new_regexp(CAGE, src, flags, proto, false); }
/* For any text, as `match` and the like have it. One that is wrong is refused at once, even if nobody uses it then. */
u32 re_any(u32 src, u32 flags, u32 proto) { return s_new_regexp(CAGE, src, flags, proto, true); }

/* ---- what Laser S can't say: functions by their place, and tables of compiled programs */

bool rx_native(u64 f, u32 t, u32 n, u32 pos, bool here, u32 out) { return ((RxFn)f)(H + t, (i32)n, (i32)pos, here, (i32 *)(H + out)); }
#ifndef REC // A training run notes which ones ran, and how often: training.c
void rx_ran(u64 row, u32 wide) {}
void rx_native_for(const S_Cage *m, u32 src, u32 flags, u64 *to, u32 n) {
  for (const struct RxC *c = P.rxs; c < P.rxs + P.nrxs; c++) {
    if (c->n != LEN(src)) continue; u32 k = 0, f = 0; for (const char *q = c->flags; *q; q++) f |= 1u << (strchr("gimsuvyd", *q) - "gimsuvyd");
    if (f == flags) while (k < c->n && c->src[k] == unit(src, k)) k++; if (f == flags && k == c->n) { to[0] = (u64)c->f8; to[1] = (u64)c->f16; return; }
  }
}
#endif
bool rx_fuel(S_Cage *m) { return !rx_over(); }
u32 rx_expand(S_Cage *m, u32 w, u32 s, u32 at, u32 what, u32 n, u32 caps, u64 named) {
  KEPT; u32 l = list_new(4); KEEP(REF(l)); expand(l, w, s, at, (i64)at + LEN(what), what, n, (u64 *)(H + caps), named); DROP; return X.unwind ? EMPTY : cat_list(l);
}

