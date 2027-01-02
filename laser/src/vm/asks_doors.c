/* The way between C and s/places.lsr and s/asks.lsr: what compiled code does with something unknown. What C and the programs call is in vm.h: one line each that leads to
   Laser S, and here is what those two ask of C, and for each what keeps it here. A `quiet` one runs nothing of the program. */
#include "vm.h"
#include "doors.h"
#define D __attribute__((visibility("hidden")))
_Static_assert(Q_USHR == S_xasks__Q_USHR && Q_GE == S_Q_GE && Q_TEXTOF == S_Q_TEXTOF && A_SUB == Q_SUB + 1 && A_USHR == Q_USHR + 1 && Q_ANY == S_Q_ANY && Q_RAPPLY == S_Q_RAPPLY, "operators and `quick` in s/asks.lsr");
_Static_assert(offsetof(struct Bound, pad) == 12 && offsetof(struct Bound, self) == 24 && offsetof(struct Bound, a) == 32, "bound_entry in s/asks.lsr");
/* HOLE says no. What stands for nothing in s/places.lsr reads as undefined. */
#define SAID(y) ({ u64 y_ = (y); if (y_ == HOLE) return false; *x = y_; true; })
/* Arguments can lie in a frame of C, or on the stack of values already. Laser S gets them there, as it only sees the heap. */
#define LYING(n, a) (LIKELY((u64)(a) - (u64)H < 1ull << 32) ? (u32)(u64)(a) : args_in(n, a))
#define NO_ROOM(n) UNLIKELY(X.vsp + (n) > VS_END)

/* ---- what is remembered: s/places.lsr */
bool named(u64 o, u32 name, u64 *x) { return SAID(s_named(CAGE, o, name)); }

/* ---- reading. These leave nearly all registers as they are, which only C can say of a function. So the long way is one of its own, and what comes first needs no frame */
static SPARES u64 g_get_more(u64 o, u32 name, u32 at) { return s_get_more(CAGE, o, name, at); }
static SPARES u64 g_geti_more(u64 o, u64 k) { return s_geti_more(CAGE, o, k, &HINT); } // HINT is a variable of C that the programs have the address of
SPARES u64 g_get(u64 o, u32 name, u32 at) { u64 x = s_g_get(CAGE, o, name, at); return LIKELY(x < HOLE) ? x : x == HOLE ? g_get_more(o, name, at) : HOLE; }
SPARES u64 g_geti(u64 o, u64 k) { u64 x = s_g_geti(CAGE, o, k, &HINT); return LIKELY(x != HOLE) ? x : g_geti_more(o, k); }
SPARES u64 g_nth_more(u64 o, i64 i) {
  if (is_ref(o) && o > NULLV) { u32 r = (u32)o; const struct Kind *k = KIND(r); if (k->what == K_ARR && k->flat && k->flat < 32 && (u64)i < LEN(r)) { u64 x = flat_at(r, (u32)i); if (LIKELY(x != HOLE)) return x; } }
  u64 x = s_g_nth(CAGE, o, i); return LIKELY(x != HOLE) ? x : g_geti_more(o, bits((f64)i)); }
u64 n_get(u64 o, u32 name, u32 at) { u64 x = s_n_get(CAGE, o, name, at); return x != HOLE ? x : g_get(o, name, at); }
bool q_get(u64 o, u32 name, u32 at, u64 *x) { return SAID(g_get(o, name, at)); }
bool q_geti(u64 o, u64 k, u64 *x) { return SAID(g_geti(o, k)); }
static SPARES bool q_len_more(u64 o, u64 *x) { return SAID(s_len_more(CAGE, o)); }
SPARES bool q_len(u64 o, u64 *x) { u64 y = s_q_len(CAGE, o); if (UNLIKELY(y == HOLE)) return q_len_more(o, x); *x = y; return true; }
bool q_global(u32 name, u64 *x) { return SAID(s_q_global(CAGE, name)); }
bool q_own_get(u64 o, u32 name, u32 at, u64 *x) { return SAID(s_q_own_get(CAGE, o, name, at)); }

/* ---- writing */
bool q_set(u64 o, u32 name, u32 at, u64 x) { return s_q_set(CAGE, o, name, at, x); }
bool q_seti(u64 o, u64 k, u64 x) { return s_q_seti(CAGE, o, k, x); }
bool q_deli(u64 o, u64 k) { return s_q_deli(CAGE, o, k); }
bool q_own_set(u64 o, u32 name, u32 at, u64 x) { return s_q_own_set(CAGE, o, name, at, x); }

/* ---- questions and operators */
bool q_has(u64 k, u64 o, u64 *x) { return SAID(s_q_has(CAGE, k, o)); }
bool q_own(u64 o, u64 k, u64 *x) { return SAID(s_q_own(CAGE, o, k, false)); }
bool q_shown(u64 o, u64 k, u64 *x) { return SAID(s_q_own(CAGE, o, k, true)); }
bool q_eq(u64 a, u64 b, bool not, u64 *x) { u64 y = s_q_eq(CAGE, a, b); *x = y ^ not; return y != HOLE; }
bool q_inst(u64 v, u64 c, u64 *x) { return SAID(s_q_inst(CAGE, v, c)); }
SPARES bool q_bin(u32 op, u64 p, u64 q, u64 *x) { return SAID(s_q_bin(CAGE, op, p, q)); }
SPARES bool q_un(u32 op, u64 p, u64 *x) { return SAID(s_q_un(CAGE, op, p)); }
bool q_add(u64 p, u64 q, bool own, u64 *x) { return SAID(s_q_add(CAGE, p, q, own)); }
bool q_join(u64 p, u32 len, u64 q, u32 own, u64 *x) { return SAID(s_q_join(CAGE, p, len, q, own)); }
bool q_cat(u32 n, u64 *a, u64 *x) { if (NO_ROOM(n)) return false; KEPT; u64 y = s_q_cat(CAGE, LYING(n, a), n); DROP; return SAID(y); }

/* ---- what compiled code makes */
bool q_regex(u32 text, u32 flags, u32 made, u64 *x) { return SAID(s_q_regex(CAGE, text, flags, made)); }
bool q_parts(u32 made, u32 n, const u64 *p, u64 *x) { if (NO_ROOM(n * 2)) return false; KEPT; bool ok = s_q_parts(CAGE, LYING(n * 2, p), n, made, x); DROP; return ok; }
bool q_list(u32 made, u32 n, const u64 *a, u64 *x) { if (NO_ROOM(n)) return false; KEPT; u64 y = s_q_list(CAGE, LYING(n, a), n, made); DROP; return SAID(y); }
u64 rest_of(u32 n, const u64 *a, u32 from, u32 kind) { // without room, `args_in` has thrown, and the list is empty
  KEPT; u32 at = n > from ? LYING(n - from, a + from) : 0; u64 y = s_rest_of(CAGE, at, at ? n - from : 0, kind); DROP; return y;
}
u64 args_from(u64 f, u64 l) { return s_args_from(CAGE, f, l); }
bool q_cget(u64 c, u64 *x) { return SAID(s_q_cget(CAGE, c)); }
bool q_cset(u64 c, u64 x) { return s_q_cset(CAGE, c, x); }

/* ---- calls: the arguments are in a frame of compiled code, and go to the stack of values, where the collector finds them */
bool q_call(u64 f, u64 self, u32 n, const u64 *a, u32 site, u32 made, u64 *x) {
  CALLED(f, site);
  u64 *v = X.vsp; if (UNLIKELY(v + n + 2 > VS_END)) return false;
  v[0] = f; v[1] = self; for (u32 i = 0; i < n; i++) v[2 + i] = a[i];
  if (is_ref(f) && f > NULLV && HDR((u32)f) == G_NATIVE && NAT((u32)f)->fast) { u64 y = s_q_shortcut(CAGE, (u32)(u64)v, n, NAT((u32)f)->fast); if (LIKELY(y != HOLE)) { if (UNLIKELY(P.sites[site].ret)) return s_q_came(CAGE, y, site, x); *x = y; return true; } }
  X.vsp = v + 2 + n; bool ok = s_q_call(CAGE, (u32)(u64)v, n, site, made, x); X.vsp = v; return ok;
}
bool q_await(u64 v, u32 site, u64 *x) { return s_q_await(CAGE, v, site, x); }

/* ---- all of it is outside of the cage: arguments in a frame of C, and the variables of a program, which it can have changed to hold anything */
bool q_argat(u64 k, u32 n, const u64 *p, u64 rest, u64 *x) {
  if (!isnum(k)) return false;
  i64 i = idx(dbl(k)); u32 l = i >= n ? body(rest) : 0; *x = (u64)i < n ? p[i] : l && (u64)(i - n) < LEN(l) ? a_get(l, i - n) : UNDEFV; return true;
}
bool q_gget(u32 g, u64 *x) { u64 y = X.broken ? W.gv[g] : global_get(g); if (y == HOLE) return false; seen_v(y); *x = y; return true; }
bool q_gset(u32 i, u64 v) { // Only once it has been set, as setting it too early is an error.
  if (!X.broken && P.gloose && P.gloose[i]) { if (global_seen(i) == HOLE) return false; W.gv[i] = v; return true; }
  if (X.broken || !P.gset[i] || !fits(v, P.globs[i])) return false;
  P.glob_set(i, v); return true;
}
D u64 ask_exported(S_Cage *m, u32 i) {
  const struct GAt *q = P.gat && !X.broken && !(P.gloose && P.gloose[i]) && P.gset[i] && P.gat[i].what ? &P.gat[i] : NULL;
  u64 y = q ? q->what == 1 ? q->known : q->what == 2 ? REF(*(const u32 __attribute__((may_alias)) *)q->at) : *(const u64 __attribute__((may_alias)) *)q->at : X.broken ? W.gv[i] : global_get(i);
  if (y != HOLE) seen_v(y); // A text that something else can see now doesn't grow in place any more.
  return y;
}

/* ---- the tables that the compiler has written for a program */
D u32 ask_made_re(const S_Cage *m, u32 made) { return made ? P.made[made].re : 0; }

/* ---- functions of C, or of the program */
D bool ask_size_usual(const S_Cage *m, bool set) { return size_usual(set); }
D u32 ask_quick(const S_Cage *m, u32 r) { return NAT(r)->def->quick; }

