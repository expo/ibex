/* The way between C and s/objects.lsr, s/elements.lsr and s/defining.lsr. What C calls is in vm.h: one line each that leads to Laser S. Here is what those three
   ask of C, and for each what keeps it here. A `quiet` one runs nothing of the program. */
#include "vm.h"
#define D __attribute__((visibility("hidden")))
_Static_assert(sizeof(struct Prop) == sizeof(S_Own) && offsetof(struct Prop, flags) == offsetof(S_Own, flags), "Own");
_Static_assert(offsetof(struct Arr, cap) == 8 && offsetof(struct Arr, data) == 12 && offsetof(struct Re, last) == 16 && offsetof(struct Re, fixed) == 28, "List and Regexp in s/objects.lsr");
_Static_assert(offsetof(struct Fun, props) == 8 && offsetof(struct Nat, props) == 4 && offsetof(struct Bound, props) == 8 && offsetof(struct Map, proto) == 20 && offsetof(struct Re, props) == 4 && offsetof(struct Buf, props) == 16 && offsetof(struct View, props) == 16 && offsetof(struct Proxy, props) == 16, "EXTRAS_AT in s/objects.lsr");
_Static_assert(offsetof(struct Proxy, target) == 8 && offsetof(struct Proxy, handler) == 12 && offsetof(struct Pair, pad) == 4 && offsetof(struct Pair, get) == 8 && P_ERR == S_P_ERR && P_BARE == S_P_BARE && X_LENRO == S_X_LENRO && X_SEALED == S_X_SEALED && X_FROZEN == S_X_FROZEN, "s/objects.lsr");

/* ---- what the programs' bitcode asks for by these names */
u64 a_get(u32 r, i64 i) { return s_a_get(CAGE, r, (u32)i); }
u32 list_new(u64 cap) { return s_list_new(CAGE, (u32)cap); }
bool is_fixed(u64 v, bool frozen) { return s_is_fixed(CAGE, v, frozen); }
/* Freezing a prototype ends what compiled code relies on, so it can't go on after it. */
bool q_freeze(u64 x) { if (!s_q_freeze(CAGE, x)) return false; if (UNLIKELY(X.broken) && !X.unwind) { X.result = x; X.unwind = 3; } return true; }
/* They leave nearly all registers as they are, which only C can say of a function. */
#define MORE(name, call) SPARES bool name { u64 x_ = call; if (UNLIKELY(x_ == HOLE)) return false; *y = x_; return true; }
MORE(k_push_more(u32 r, u64 x, u64 *y), s_push_more(CAGE, r, x))
MORE(k_at_more(u32 r, f64 d, u64 *y), s_at_more(CAGE, r, d))
MORE(k_set_more(u32 r, u64 k, u64 x, u64 *y), s_set_more(CAGE, r, k, x))
MORE(k_add_more(u32 r, u64 k, u64 *y), s_add_more(CAGE, r, k))

/* ---- messages */
/* text: from C what it says, and from s/rare.lsr and s/private.lsr a small number. */
D void ask_fail_twice(S_Cage *m, u64 key, u64 text) { char b[100]; msg_name(key, b, 80); throws(text == 1 ? "TypeError: Cannot initialize %s twice on the same object" : text == 2 ? "TypeError: Cannot initialize private methods of a class twice on the same object" : (const char *)text, b); }

/* ---- variables of C, and tables that the compiler has written for a program, which lie outside of the cage */
D u64 ask_static(const S_Cage *m, u32 at) { return P.glob_get(at); }
D void ask_set_static(S_Cage *m, u32 at, u64 x) { P.glob_set(at, x); }
D i32 ask_native_length(const S_Cage *m, u32 r) { return NAT(r)->def->len; }
D u32 ask_native_name(S_Cage *m, u32 r) { return s_nat_name(m, (const S_Def *)NAT(r)->def); }
/* Whether a name is in one of the lists of a program: 0 it has no such list, 1 no, 2 yes. NONE asks for `console`, which has no number of its own. */
D u32 ask_listed(const S_Cage *m, u32 which, u32 name) {
  const u32 *l = which == S_TAKEN ? P.taken : which == S_ENUMS ? P.enums : P.added; u32 n = which == S_TAKEN ? P.ntaken : which == S_ENUMS ? P.nenums : P.nadded, i = 0;
  if (which == S_TAKEN ? !l : !n) return 0;
  if (name == NONE) name = word("console");
  while (i < n && l[i] != name) i++;
  return i < n ? 2 : 1;
}
/* Whether the prototype r of a class gets this name after its class is made: 0 no, 1 only as a value, 2 as anything. */
D u32 ask_late(const S_Cage *m, u32 r, u32 name) {
  for (u32 i = 0; i < P.nlates; i++) { const u32 *l = P.lates + i * 3; if (l[1] == name && W.protos[l[0]] && rbody((u32)W.protos[l[0]]) == r) return l[2] ? 2 : 1; }
  return 0;
}

/* ---- training runs, and builds that say why something lost its form. All of it is empty in what ships */
D void ask_missed(const S_Cage *m, u32 h, u32 what, u32 name, u64 x) {
#ifdef COUNT
  made_plain("did not fit any more");
#endif
  MISS(h, what, name, x)
}

