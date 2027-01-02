/* What s/rare.lsr, s/private.lsr and s/literals.lsr ask of C: the tables that the compiler has written for a program, the texts that grow in place, and pieces that are C. */
#include "vm.h"
#define D __attribute__((visibility("hidden")))
_Static_assert(offsetof(struct GState, regs) == 40 && offsetof(struct GState, obj) == 24 && offsetof(struct Made, lit) == 4 * S_MADE_LIT && offsetof(struct Made, cell) == 4 * S_MADE_CELL && offsetof(struct Made, re) == 4 * S_MADE_RE, "s/rare.lsr knows these places");

/* ---- variables of the program */
D u64 ask_global(S_Cage *m, u32 g) { return global_get(g); }
D void ask_global_set(S_Cage *m, u32 g, u64 x) { global_set(g, x); }
D u32 ask_global_name(const S_Cage *m, u32 g) { return P.gnames[g]; }

/* ---- texts */
D u32 ask_cat(S_Cage *m, u32 at, u32 n) {
  const u64 *v = (const u64 *)(H + at); u32 few[32], *q = n <= 32 ? few : malloc(n * 4ull); for (u32 i = 0; i < n; i++) q[i] = (u32)v[i]; // apart from the cage, which s_str_over changes
  u32 r = str_cat((int)n, q); if (q != few) free(q); return r;
}

/* ---- what the compiler says of a program */
D u32 ask_made_field(const S_Cage *m, u32 at, u32 field) { return ((const u32 *)&P.made[at])[field]; }
/* What `class` gives. Compiled code has one of each class, which is for the first time that it is made, and only with the parent that was expected: its methods find those of the parent by the class. */
D u64 ask_class(S_Cage *m, u32 cid, u64 p, u32 base, u32 list) {
  u32 cell = P.classes[cid].cell; i32 q = cell ? P.parent[cid] : -1; bool first = cell && !X.broken && !LEN(cell);
  if (first && (p == HOLE ? q < 0 : q >= 0 && p == REF(P.classes[q].cell) && (!IS_OLD(q) || old_live((u32)q)))) { LEN(cell) = 1; return REF(cell); }
  // The one that was made ready when compiled code lost its hold has the parent that was expected too.
  if (cell && EARLY && EARLY[cid] && WHAT(cell) >= K_LAZY && (p == HOLE ? q < 0 : q >= 0 && !IS_OLD(q) && is_object(p) && body(p) == body(REF(P.classes[q].cell)))) { EARLY[cid] = false; return REF(cell); }
  if (first && q >= 0) breaks();
  return REF(class_new(cid, p, (const u64 *)(H + base), (const u16 *)(H + list)));
}
D u32 ask_template_text(const S_Cage *m, u32 id, u32 i) { return P.strings[P.nstrings + P.templates[id] + i]; }

/* ---- functions, and the rest */
D u64 ask_args_cut(S_Cage *m, u64 to, u64 f, u64 k, u32 count, bool has, u32 n, u32 at, u32 kind) { return args_cut(to, f, k, count, has, n, (const u64 *)(H + at), kind); }
D void ask_unsupported(S_Cage *m, u32 name) { char b[200]; msg_name(REF(name), b, 180); lacks("%s", b); }
