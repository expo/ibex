/* What s/calls.lsr and s/resume.lsr can't say themselves: the names that the rest of the runtime and compiled programs call, what lies outside of the heap, which are the
   tables of a compiled program, and calls to an address that is only known when the program runs. */
#include "vm.h"
#include "with.h"
#include "doors.h"
#define D __attribute__((visibility("hidden")))
_Static_assert(sizeof(struct Site) == sizeof(S_Site) && sizeof(struct Go) == sizeof(S_Entry) && sizeof(struct Loop) == sizeof(S_Entry)
  && offsetof(struct Go, regs) == 16 && offsetof(struct Loop, regs) == 16 && sizeof(struct Slip) == sizeof(S_Slip) && offsetof(struct Slip, in) == offsetof(S_Slip, timing) && offsetof(struct World, fn) == 36 && offsetof(struct World, refused) == 44 && offsetof(struct World, newt) == 48 && sizeof(struct Root) == 16
  && FORMS_AT == S_FORMS_AT && KS_AT == S_CODE_END && CACHES_AT == S_CACHES && offsetof(struct GState, state) == 16 && offsetof(struct GState, at) == 32, "calls.lsr and resume.lsr know these places");
#define AT(x) ((const u64 *)(H + (x)))

/* ---- the names of vm.h */
bool callable(u64 v) { return s_callable(CAGE, v); }
bool is_ctor(u64 v) { return s_constructor(CAGE, v); }
bool instance_of(u64 v, u64 c) { return s_is_instance(CAGE, v, c); }
u64 call(u64 f, u64 self, u32 n, const u64 *a, Mk m) { return s_call(CAGE, f, self, (u64)a, n, (u64)m); }
u64 construct(u64 f, u32 n, const u64 *a, u64 newt, Mk m) { return s_make(CAGE, f, newt, (u64)a, n, (u64)m); }
u64 run_fn(u32 fn, u32 env, u64 self, u32 n, const u64 *a) { return s_run_fn(CAGE, fn, env, self, (u64)a, n); }
/* For whoever has nowhere else to keep the values. */
u64 call_c(u64 f, u64 self, u32 n, const u64 *a) { KEPT; KEEP(f); KEEP(self); u32 at = args_kept(n, a); u64 x = n && !at ? UNDEFV : s_call(CAGE, f, self, HEAP_AT | at, n, 0); DROP; return x; }

/* ---- the names that compiled programs call */
u32 gen_new(u32 fn) { if (UNLIKELY(!W.begun)) realm(); return s_gen_new(CAGE, fn); }
void it_bad(u64 x) { s_it_bad(CAGE, x); }
u64 it_op(u32 what, u64 t, u64 x, u32 site) { if (!W.begun) realm(); return s_it_op(CAGE, what, t, x, site); }
#define GIVES(y) { u64 y_ = (y); if (y_ == HOLE) return false; *x = y_; return true; }
bool q_got(u64 o, u32 name, u32 at, u32 site, u64 *x) GIVES(s_q_got(CAGE, o, name, at, site))
__attribute__((cold)) bool q_proxy_len(u64 o, u32 site, u64 *x) GIVES(s_q_proxy(CAGE, o, TV(length), site))
bool q_proxy_geti(u64 o, u64 k, u32 site, u64 *x) GIVES(s_q_proxy(CAGE, o, k, site))
bool q_sets(u64 o, u32 name, u64 val, u32 site) { return s_q_sets(CAGE, o, name, val, site); }
bool q_proxy_seti(u64 o, u64 k, u64 val, u32 site) { return s_q_proxy_put(CAGE, o, k, val, site); }
/* `SPARES` is a way to call that only C knows. In a build for tests all compiled copies are given up at some time. */
static void giving_up(void) {
  if (!W.begun) realm();
#ifdef STRESS
  if (leave_break) breaks();
#endif
}
#define ASIDE(s) P.save, (s)->n, P.regs + (s)->regs, (s)->n
SPARES __attribute__((cold)) u64 resume(void) { giving_up(); u32 i = X.site; STEPPED return s_resume(CAGE, i, ASIDE(P.sites + i)); }
__attribute__((cold)) u64 resume_in(u32 g) { giving_up(); u32 i = X.site; return s_resume_in(CAGE, g, i, ASIDE(P.sites + i)); }
SPARES __attribute__((cold)) u64 resume_for(struct Slip *s) { const bool bad = s->bad; u64 r = resume(); if (!bad) s_slipped((S_Slip *)s); return r; }
u32 slip_turn(struct Slip *s) { return s_slip_turn((S_Slip *)s); }
void slip_done(struct Slip *s) { s_slip_done((S_Slip *)s); }
D u64 ticks(void) {
#ifdef __aarch64__
  u64 t; __asm__ volatile("mrs %0, cntvct_el0" : "=r"(t)); return t;
#else
  return __builtin_ia32_rdtsc();
#endif
}

D u64 to_loop(S_Cage *m, u32 pc, u32 base, u32 f, u32 env) { return s_run(m, pc, base, f, env); }      // see calls.lsr

/* ---- calls to an address */
#define ARGS ((const u64 *)args)
D void copied(S_Cage *m, u32 to, u64 args, u32 n) { u64 *p = (u64 *)(H + to); for (u32 i = 0; i < n; i++) { p[i] = ARGS[i]; __asm__ volatile("" ::: ); } }      // mostly two or three: a call of memcpy costs more
D u64 brought(S_Cage *m, u64 args, u32 n) { u32 at = args_in(n, ARGS); return at ? HEAP_AT | at : 0; }
D u64 to_native(S_Cage *m, u32 f, u64 self, u64 args, u32 n, u64 made) { return NAT(f)->def->fn(self, n, ARGS, (Mk)made); }
D u64 to_copy(S_Cage *m, u64 copy, u32 env, u64 self, u64 args, u32 n) { u64 x = ((const struct Clone *)copy)->run(env, self, n, ARGS); if (X.unwind == 3) { X.unwind = 0; x = X.result; } return x; }
D u64 to_copies(S_Cage *m, u32 fn, u32 env, u64 self, u64 args, u32 n) { u64 x; return !compiled(fn, env, self, n, ARGS, &x) ? HOLE : X.unwind ? UNDEFV : x; }
D u64 to_goer(S_Cage *m, u32 s, u64 sent, u32 mode) { const struct Go *g = &P.gos[GS(s)->at - 1]; return g->run(s, sent, mode, g->at); }

/* ---- tables outside of the heap */
IN bool fits_all(const struct Clone *c, u32 np, u64 self, u32 n, const u64 *a) {
  const u32 *t = &P.fitlists[c->fits]; if (!FITS1(self, t[0])) return false;
  for (u32 i = 0; i < np; i++) if (!FITS1(i < n ? a[i] : UNDEFV, t[i + 1])) return false;
  return true;
}
D bool copy_takes(const S_Cage *m, u64 copy, u32 fn, u64 self, u64 args, u32 n) { return fits_all((const struct Clone *)copy, P.fns[fn].nparams, self, n, ARGS); }
D bool is_ready(const S_Cage *m, u32 need) { return need <= X.set || ready(need); }
D u64 copy_for(const S_Cage *m, u32 fn, u64 self, u64 args, u32 n) { const struct Fn *p = &P.fns[fn]; for (const struct Clone *c = &P.clones[p->clones], *e = c + p->nclones; c < e; c++) if (is_ready(m, c->need) && fits_all(c, p->nparams, self, n, ARGS)) return (u64)c; return 0; }
D bool is_maker(const S_Cage *m, u32 f) { return NAT(f)->def->what >= D_CTOR; }
D bool is_stream(const S_Cage *m, u32 f) { return NAT(f)->def->fn == ag_next; }
D void site_at(const S_Cage *m, u32 i, S_Site *s) { memcpy(s, P.sites + i, sizeof *s); }
D void goer_at(const S_Cage *m, u32 i, S_Entry *e) { memcpy(e, P.gos + i, sizeof *e); }
D void loop_at(const S_Cage *m, u32 i, S_Entry *e) { memcpy(e, P.loops + i, sizeof *e); }
D u32 goers(const S_Cage *m) { return P.ngos; }
D u32 loops(const S_Cage *m) { return P.nloops; }
D bool all_fit(S_Cage *m, u32 base, u32 regs, u32 want, u32 n) { u32 i = 0; while (i < n && fits(AT(base)[P.regs[regs + i]], P.fitlists[want + i])) i++; return i == n; }
D i32 line_of(const S_Cage *m, u32 pc) { return line_at(pc); }

/* ---- what run.c and policy.c say */
D u32 ask_handler(const S_Cage *m, u32 at);
D bool catches(const S_Cage *m, u32 pc) { return ask_handler(m, (u32)CODE_AT + pc * 2) != 0; }
D bool more_fuel(S_Cage *m, u32 fn) { if (--X.fuel >= 0 || refuel()) return true; leave(line_at(P.fns[fn].entry), over_why()); return false; }
D void collects(S_Cage *m) { POLL }

/* ---- builds for tests */
D u64 shaken(S_Cage *m, u64 x) {
#ifdef STRESS
  X.result = x; KEPT; KEEP(x); if (leave_loose && !X.unwind) for (u64 *p = (u64 *)VS; p < X.vsp; p++) { u32 r = is_ref(*p) ? body(*p) : 0; if (r && KIND(r)->mine && WHAT(r) != K_IT && WHAT(r) != K_SYM && WHAT(r) != K_CELL) loosen(r); } DROP;
#endif
  return x;
}
