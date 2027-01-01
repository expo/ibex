/* The way between C and s/layouts.lsr, s/orders.lsr, s/fits.lsr, s/forms.lsr, s/loosen.lsr and s/classes.lsr. What the interpreter calls is in vm.h: one line each that leads to Laser S.
   Here is what those can't say themselves, and for each the reason. */
#include "vm.h"
#define D __attribute__((visibility("hidden")))
#define K (&CAGE->kept.layouts)
_Static_assert(sizeof(struct Slot) == 24 && offsetof(struct Slot, mem) == 12 && offsetof(struct Slot, rank) == 14 && offsetof(struct Slot, known) == 16 && sizeof(struct Fit) == 32 && offsetof(struct Fit, objs) == 4 && offsetof(struct Fit, lo) == 16, "Slot and Fit in s/layouts.lsr");
_Static_assert(sizeof(struct Class) == 28 && offsetof(struct Class, private) == 24 && sizeof(struct Method) == 24 && offsetof(struct Method, caps) == 20 && sizeof(struct Held) == 16 && offsetof(struct Held, val) == 8, "Class, Method and Held in s/layouts.lsr");
_Static_assert(sizeof(struct Cache) == 24 && offsetof(struct Cache, epoch) == 12 && sizeof(struct Root) == 16 && offsetof(struct Fun, was) == 16 && offsetof(struct Fun, as) == 20 && offsetof(struct Fun, caps) == 24, "s/forms.lsr and s/classes.lsr");
_Static_assert(sizeof(struct Pos) == 6 && offsetof(struct Tab, at) == 8, "s/orders.lsr");

/* ---- the tables of a program. They lie outside of the cage, where only C can read */
static u32 nfits, fitlen; static u8 *nofits;
struct FormsHead *FT; bool *EARLY;
/* A program calls this first of all, when there is no heap yet. `n`: one more than it has fits. */
void fits_start(u32 n, u32 nkinds) { nfits = n ? n - 1 : 0; fitlen = (KIND0 + 4 * nkinds) / 8 + 1; nofits = calloc(fitlen, 1); for (u32 i = 0; i < n; i++) P.fitmap[i] = nofits; }
__attribute__((cold)) static void no_room(void) { fprintf(stderr, "the program is too large\n"); exit(3); }
static u32 room_for(const void *from, u64 size) { u32 at = s_lasting(CAGE, size); if (!at) no_room(); if (from) memcpy(H + at, from, size); return at; }
/* Whether an object of the program can have a property for which something above it has a say from the start: a field that covers a getter or setter of its class or one above that, or `__proto__`.
   If it is deleted and set again, that is asked. All others only have such a thing above them once somebody puts it there: has_say in s/objects.lsr. */
static bool covers(void) {
  for (u32 i = 0; i < P.nkinds; i++) {
    const struct Kind *k = &P.kinds[i]; const struct Slot *s = P.slots + k->slots; if (k->what != K_REC) continue;
    for (u32 j = 0; j < k->n; j++) if (s[j].name == T___proto__) return true;
    for (i32 c = k->id && k->id <= P.nclass ? (i32)k->id - 1 : -1; c >= 0; c = P.parent ? P.parent[c] : -1) for (u32 n = 0; n < P.classes[c].n; n++) {
      const struct Method *a = &P.methods[P.classes[c].methods + n]; if (!a->kind || a->fixed) continue;
      if (a->computed) return true;
      for (u32 j = 0; j < k->n; j++) if (s[j].name == a->key) return true;
    }
  }
  return false;
}
void tables_in(void) {
  u32 slots = 0, objs = 0, methods = 0;
  for (u32 i = 0; i < P.nkinds; i++) { const struct Kind *k = &P.kinds[i]; if ((k->what == K_REC || k->what == K_ROW || k->what == K_FUNC || k->what == K_CLASS) && k->n && k->slots + k->n > slots) slots = k->slots + k->n; }
  for (u32 i = 0; P.nkinds && i < P.nfns; i++) if (P.fns[i].hdr && P.fns[i].caps + P.fns[i].ncaps > slots) slots = P.fns[i].caps + P.fns[i].ncaps;
  for (u32 i = 0; i < nfits; i++) if (P.fits[i].n && P.fits[i].objs + P.fits[i].n > objs) objs = P.fits[i].objs + P.fits[i].n;
  for (u32 i = 0; i < P.nclass; i++) if (P.classes[i].methods + P.classes[i].n > methods) methods = P.classes[i].methods + P.classes[i].n;
  if (slots > (S_FITS_AT - S_SLOTS_AT) / sizeof *P.slots || nfits > (S_LASTING_ENDS - S_FITS_AT) / sizeof *P.fits) no_room();
  memcpy(H + S_SLOTS_AT, P.slots, slots * sizeof *P.slots); P.slots = (struct Slot *)(H + S_SLOTS_AT);
  if (nfits) { memcpy(H + S_FITS_AT, P.fits, nfits * sizeof *P.fits); P.fits = (struct Fit *)(H + S_FITS_AT); }
  // A place for whole numbers may have no other limit than that they are exact. It gets that one here, so nobody has to ask for it later.
  for (struct Fit *f = (struct Fit *)P.fits, *e = f + nfits; f < e; f++) if (f->num & 1) { f->lo = fmax(f->lo, -0x1p53); f->hi = fmin(f->hi, 0x1p53); }
  X.side += slots * sizeof *P.slots + nfits * sizeof *P.fits; if (covers()) W.above = true;
  K->top = S_FITS_AT + nfits * (u32)sizeof *P.fits; K->kinds = P.nkinds; K->n_classes = P.nclass; K->functions = P.nfns; K->caches = P.ncache;
  K->fit_kinds = room_for(P.fitobjs, objs * 4ull); K->classes = room_for(P.classes, P.nclass * sizeof *P.classes); K->methods = room_for(P.methods, methods * sizeof *P.methods);
  if (P.parent) K->parents = room_for(P.parent, P.nclass * 4ull);
  if (P.live) { K->held = room_for(P.held, P.heldat[P.nclass] * sizeof *P.held); K->held_from = room_for(P.heldat, (P.nclass + 1) * 4ull); K->over = room_for(P.over, P.nclass * 4ull); K->live = room_for(P.live, P.nclass); K->tries = room_for(NULL, P.nclass); }
  W.protos = (u32 *)(H + (K->protos = room_for(NULL, P.nclass * 4ull))); W.stat = (u32 *)(H + (K->statics = room_for(NULL, P.nclass * 4ull))); EARLY = (bool *)(H + (K->early = room_for(NULL, P.nclass)));
  K->methods_used = room_for(NULL, P.nfns);
  if (P.nkinds) { K->masks = room_for(NULL, HEADS * 4); K->named = room_for(NULL, HEADS * 4); }
#ifdef LOSSES
  K->strict = 1;
#endif
#ifndef REC
  // The interpreter's own forms. Compiled code has kinds of its own, and expects dictionaries of what it doesn't know.
  if (P.nkinds) return;
  FT = (struct FormsHead *)(H + FORMS_AT); W.first = FT->first = (u32)(HEADS - S_FORMS);
#endif
}

/* ---- what compiled code reads in tables of its own, outside of the cage */
D void ask_fitted(const S_Cage *m, u32 at, u32 h) {
  u8 *f = P.fitmap[at]; if (UNLIKELY(f == nofits)) f = P.fitmap[at] = calloc(fitlen, 1);
  f[h >> 3] |= (u8)(1 << (h & 7));
  u32 b = P.fitbit[at]; if (b != 0xFFFF) P.fitted[(u64)(b >> 6) * P.nheads + h] |= 1ull << (b & 63);
}
D void ask_live(const S_Cage *m, u32 c) { P.live[c] = 1; }
D void ask_held(const S_Cage *m, u32 i, bool yes) { P.isheld[i] = yes; }
D void ask_moved(const S_Cage *m) { MOVED++; }
D u32 ask_made(const S_Cage *m, u64 made, u32 which) { return ((const u32 *)made)[which]; }
D void ask_leave(S_Cage *m) { for (u32 i = 0; i < P.nglob; i++) W.gv[i] = global_get(i); }

/* ---- the variables of a program, which are variables of C */
/* Whether the first n globals, in the order in which the program sets them, have been set by now. Compiled code reads them without a question. */
bool ready(u32 n) { while (X.set < P.norder && P.gset[P.order[X.set]]) X.set++; return n <= X.set; }
/* What a global holds, which something else can see from now on. */
u64 global_seen(u32 i) { u32 g = CAGE->kept.realm.grown; if (W.gv[i] == HOLE && WORD(g, i)) { W.gv[i] = WORD(g, i); WORD(g, i) = 0; } return W.gv[i]; }
IN bool gloose(u32 i) { return P.gloose && P.gloose[i]; }
/* HOLE if it is a variable that must not be read yet. */
u64 global_get(u32 i) { return X.broken || gloose(i) ? global_seen(i) : P.gset[i] ? P.glob_get(i) : P.lexical[i] ? HOLE : UNDEFV; }
void global_set(u32 i, u64 v) {
  if (!X.broken && !gloose(i) && !fits(v, P.globs[i])) {
    if (P.gsoft && P.gsoft[i]) { P.gloose[i] = P.gset[i] = 1; X.loose++; if (P.gsoft[i] == 2 && !X.cracked) X.cracked = 1u << 31 | i; FORM_LOST(i, true) MISS(i, 'g', 0, v) } else breaks();
  }
  if (X.broken || gloose(i)) W.gv[i] = v; else { P.glob_set(i, v); P.gset[i] = 1; }
}

/* ---- what compiled programs call by these names */
/* It leaves nearly all registers as they are, which only C can say of a function. So what it can say without a call it says here.
   No branch asks whether a number is whole: often every other one is, and then the processor guesses wrong. */
SPARES bool fits(u64 v, u32 at) {
  if (!at) return true;
  if (isnum(v)) {
    const struct Fit *f = &P.fits[at]; f64 x = dbl(v);
    if (LIKELY((f->bits >> 5 & 1) & (x >= f->lo) & (x <= f->hi) & (v != 1ull << 63) & (~f->num & 1 | (x == __builtin_trunc(x))))) return true;
  } else if (LIKELY(fits_known(v, at))) return true;
  else if (!X.cracked && (is_bool(v) || (v < TAGB && (u32)v < 2))) return false; // no place has opened yet, and these are never looked up
  return s_fits(CAGE, v, at);
}
/* A table of the names that a list has, for a loop over these. */
const struct Tab *TAB, *NOTAB;
static bool tabbed(bool ok) { TAB = ok && K->tab ? (const struct Tab *)(H + K->tab) : NULL; return ok; }
u32 forward(u32 r) { return s_led(CAGE, r); }
u32 as_kind(u32 r, u32 h) { return h ? s_as_kind(CAGE, r, h) : r; }
u32 in_order(u32 r, u8 *out) { return s_in_order(CAGE, r, out); }
void ranks_again(u32 r) { s_ranks_again(CAGE, r); }
bool old_live(u32 c) { return s_old_live(CAGE, c); }
u64 old_proto(u32 c) { return s_old_proto(CAGE, c); }
/* What a class of the program gives for `prototype`, which nothing can replace. */
u64 its_proto(u32 c) { if (!W.begun) realm(); return REF(s_class_proto(CAGE, c)); }
/* What compiled code hands on is in variables of C, and Laser S sees only the heap. */
u64 q_fun(u32 fn, const u64 *caps) { u64 *v = X.vsp; for (u32 i = 0; i < P.fns[fn].ncaps; i++) v[i] = caps[i]; return s_closure(CAGE, fn, PLACE(v), 0); }
bool q_lit(u32 made, u32 n, const u64 *p, u64 *x) { return s_lit(CAGE, P.made[made].lit, p, n * 2, x); }
bool q_lit_at(u32 made, u32 n, u64 *p, u64 *x) { return s_lit_at(CAGE, P.made[made].lit, p, n * 2, x); }
bool q_omit(u64 v, u32 made, u32 n, const u64 *not, u64 *x) { return s_omit(CAGE, v, P.made[made].lit, not, n, x); }
bool q_keys_at(u64 v, u32 h, bool shared, u64 *y) { return tabbed(s_keys_at(CAGE, v, h, shared, y)); }
bool q_keys(u64 v, u32 made, bool shared, u64 *y) { return q_keys_at(v, made ? P.made[made].arr : 0, shared, y); }
bool q_forin(u64 v, u32 made, bool shared, u64 *y) { return tabbed(s_names_in(CAGE, v, P.made[made].arr, shared, y)); }
bool copy_in(u64 to, u64 v, u32 n, const u64 *not) {
#ifdef REC // So that it is known what goes through the loop.
  return false;
#endif
  return s_copy_in(CAGE, to, v, not, n);
}
/* A copy is a function of C, with its arguments in C. */
bool compiled_far(u32 fn, u32 env, u64 self, u32 n, const u64 *a, u64 *out) {
  const struct Fn *f = &P.fns[fn];
  for (const struct Clone *c = &P.clones[f->clones], *e = c + f->nclones; c < e; c++) {
    const u32 *t = &P.fitlists[c->fits];
    bool ok = (c->need <= X.set || ready(c->need)) && FITS1(self, t[0]);
    for (u32 i = 0; ok && i < f->nparams; i++) ok = FITS1(i < n ? a[i] : UNDEFV, t[i + 1]);
    if (!ok) continue;
    u64 r = c->run(env, self, n, a);
    if (X.unwind == 3) { X.unwind = 0; r = X.result; }
    *out = r;
    return true;
  }
  ALONE(fn);
  return false;
}

/* ---- what is C itself: the start of a program (realm.c) and regular expressions */
D void ask_begin(S_Cage *m) { if (!W.begun) realm(); }
D u32 ask_lazy(S_Cage *m, u32 r) { if (!W.begun) realm(); return re_new(KIND(r)->slots, KIND(r)->fit, IP(I_REGEXP)); }

/* ---- training runs write down what these made: training.c */
D void ask_lost(const S_Cage *m, u32 h) { FORM_LOST(h, false) }
/* A class. Both the registers and the list of them lie in the heap. */
u32 class_new(u32 cid, u64 parent, const u64 *R, const u16 *l) {
  u32 f = s_class_new(CAGE, cid, parent, PLACE(R), PLACE(l));
#ifdef REC
  if (f) rec_class(cid, parent, f);
#endif
  return f;
}
