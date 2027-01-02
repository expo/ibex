/* What s/promises.lsr and s/jobs.lsr can't say themselves: the table of the functions that programs see, the names that the rest of the runtime
   and compiled programs call, and what only the system knows. */
#include "vm.h"
#include "doors.h"
#include <time.h>
#define D __attribute__((visibility("hidden")))
_Static_assert(offsetof(struct World, later) + W_AT == S_STATE && offsetof(struct Later, jobs) == S_JOBS - S_STATE && offsetof(struct Later, clock) == S_CLOCK - S_STATE && offsetof(struct Later, plain_in) == 128 && offsetof(struct Later, seen) == 136 && sizeof(struct Later) == 416
  && sizeof(struct PState) == 24 && offsetof(struct PState, called) == 6 && offsetof(struct PState, value) == 16 && offsetof(struct GState, obj) == 24 && offsetof(struct GState, at) == 32 && offsetof(struct GState, regs) == 40, "Later in s/jobs.lsr, Promise and Sleeper in s/promises.lsr");

/* ---- the names of vm.h */
bool k_settled(u64 f, u64 self, u64 x) { return s_k_settled(CAGE, f, self, x); }
bool pr_check(void) { return s_pr_check(CAGE); }
u64 async_call(u32 s) { return s_async(CAGE, s); }
u64 agen_next_direct(u64 self, u64 v) { return s_ask(CAGE, self, v, GO_NEXT); }
int finish_up(void) { s_run_jobs(CAGE, true); all_gone(); return ended(); }
void timer_clear(f64 id) { s_end_later(CAGE, bits(id)); }
void timer_idle(f64 id, bool idle) { s_idle_later(CAGE, bits(id), idle); }
u64 later(u64 f, f64 ms, bool again, u32 n, const u64 *a) { u32 l = 0; if (n) { l = list_new(n); for (u32 i = 0; i < n; i++) push_v(l, a[i]); } return s_later(CAGE, f, REF(l), ms, again); }

/* ---- the system: threads for files, the network, and time */
bool io_busy(void); bool io_give(void); void io_wait(f64 ms); extern u64 IO_CALLBACK;
bool http_busy(void); bool http_give(void); bool http_look(void); void http_trace(void);
D void mark_host(S_Cage *m) {
  mark(ref_of(IO_CALLBACK)); http_trace();
#ifdef REC
  rec_trace();
#endif
}
D bool jobs_outside(S_Cage *m, u32 what) { return what == S_FILES_BUSY ? io_busy() : what == S_FILES_GIVE ? io_give() : what == S_NET_BUSY ? http_busy() : what == S_NET_GIVE ? http_give() : http_look(); }
D bool jobs_rest(S_Cage *m, f64 ms, bool busy) {
  fflush(stdout); if (stopped()) return false; if (busy) { io_wait(ms); return true; }
  struct timespec w = { (time_t)(ms / 1000), (long)(fmod(ms, 1000) * 1e6) }; while (nanosleep(&w, &w)) if (stopped()) return false;
  return true;
}
/* With the sign of process.exit(), which no `try` of the program sees. */
D void jobs_uncaught(S_Cage *m) { if (X.unwind != 1) return; int code = ended(); fflush(stderr); X.exc = bits(code); X.unwind = 2; X.what = "exit"; X.line = -1; }
D void jobs_stuck(void) { fflush(stdout); fprintf(stderr, "Warning: Detected unsettled top-level await\n"); exit(13); }

/* ---- what programs see */
#define DO(name, y) static JS(name) { return y; }
#define DO_ARGS(name, y) static JS(name) { u32 at = args_in(n, a); FAIL; return y; }
DO(settle_yes, s_settler(CAGE, ARG(0), true)) DO(settle_no, s_settler(CAGE, ARG(0), false)) DO(take, s_take(CAGE, ARG(0), ARG(1))) DO(after_yes, s_after(CAGE, ARG(0), true)) DO(after_no, s_after(CAGE, ARG(0), false))
DO(hand_on, s_carried(CAGE)) DO(throw_on, s_throw_carried(CAGE)) DO(one_yes, s_one(CAGE, ARG(0), true)) DO(one_no, s_one(CAGE, ARG(0), false))
D u64 jobs_def(u32 which) { static const struct Def d[] = { { "", settle_yes, 1 }, { "", settle_no, 1 }, { "", take, 2 }, { "", after_yes, 1 }, { "", after_no, 1 }, { "", hand_on, 0 }, { "", throw_on, 0 }, { "", one_yes, 1 }, { "", one_no, 1 } }; return (u64)(d + which); }
DO(c_promise, s_promise(CAGE, ARG(0))) DO(pp_then, s_then(CAGE, self, ARG(0), ARG(1))) DO(pp_catch, s_catch(CAGE, self, ARG(0))) DO(pp_finally, s_finally(CAGE, self, ARG(0)))
DO(ps_resolve, s_resolve(CAGE, self, ARG(0))) DO(ps_reject, s_reject(CAGE, self, ARG(0))) DO(ps_with, s_with_resolvers(CAGE, self)) DO_ARGS(ps_try, s_try(CAGE, self, at, n)) DO(ps_species, self)
DO(ps_all, s_many(CAGE, self, ARG(0), S_ALL)) DO(ps_settled, s_many(CAGE, self, ARG(0), S_SETTLED)) DO(ps_any, s_many(CAGE, self, ARG(0), S_FIRST_KEPT)) DO(ps_race, s_many(CAGE, self, ARG(0), S_RACE))
JS(ag_next) { return s_ask(CAGE, self, ARG(0), GO_NEXT); }
DO(ag_return, s_ask(CAGE, self, ARG(0), GO_RETURN)) DO(ag_throw, s_ask(CAGE, self, ARG(0), GO_THROW))
DO(sy_next, s_plain_step(CAGE, self, ARG(0), n, GO_NEXT)) DO(sy_return, s_plain_step(CAGE, self, ARG(0), n, GO_RETURN)) DO(sy_throw, s_plain_step(CAGE, self, ARG(0), n, GO_THROW))
DO_ARGS(g_timeout, s_timer(CAGE, at, n, 0)) DO_ARGS(g_interval, s_timer(CAGE, at, n, S_EACH_TIME)) DO_ARGS(g_immediate, s_timer(CAGE, at, n, S_AT_ONCE)) DO_ARGS(g_microtask, s_do_soon(CAGE, at, n, false))
JS(next_tick) { u32 at = args_in(n, a); FAIL; return s_do_soon(CAGE, at, n, true); }
DO(g_clear, s_clear_timer(CAGE, ARG(0), false)) DO(g_clear_interval, s_clear_timer(CAGE, ARG(0), false)) DO(g_clear_immediate, s_clear_timer(CAGE, ARG(0), true))
DO(t_ref, s_with_timer(CAGE, self, S_REF)) DO(t_unref, s_with_timer(CAGE, self, S_UNREF)) DO(t_hasref, s_with_timer(CAGE, self, S_HAS_REF)) DO(t_refresh, s_with_timer(CAGE, self, S_REFRESH)) DO(t_number, s_with_timer(CAGE, self, S_NUMBER))
DO(t_close, (s_clear_timer(CAGE, self, false), self)) DO(t_dispose, s_clear_timer(CAGE, self, false)) DO(i_dispose, s_clear_timer(CAGE, self, true))
static JS(c_timer) { THROW_TYPE("Illegal constructor"); }       // in Node it makes one that nobody has started
/* The prototype of the objects for timers. Its constructor is no global. */
static u32 timer_proto(const struct Def *c, const struct Def *t, u32 n) {
  u32 p = obj_new(G_OBJ, IP(I_OBJECT), 8); ctor(c, p); defs(p, t, n); as_proto(p); MAP(p)->proto |= F_REALM;
  i64 i = d_find(IP(I_GLOBAL), REF(word(c->name))); if (i >= 0) d_drop(IP(I_GLOBAL), i);
  return p;
}
void init_promise(void) {
  static const struct Def c = { "Promise", c_promise, 1, D_CTOR }, s[] = { { "all", ps_all, 1 }, { "allSettled", ps_settled, 1 }, { "any", ps_any, 1 }, { "race", ps_race, 1 }, { "reject", ps_reject, 1 }, { "resolve", ps_resolve, 1, D_FN, Q_PRESOLVE }, { "try", ps_try, 1 }, { "withResolvers", ps_with, 0 }, { "@@species", ps_species, 0, D_GET } },
    p[] = { { "then", pp_then, 2 }, { "catch", pp_catch, 1 }, { "finally", pp_finally, 1 } }, g[] = { { "setTimeout", g_timeout, 2 }, { "setInterval", g_interval, 2 }, { "setImmediate", g_immediate, 1 }, { "clearTimeout", g_clear, 1 }, { "clearInterval", g_clear_interval, 1 }, { "clearImmediate", g_clear_immediate, 1 }, { "queueMicrotask", g_microtask, 1 } },
    ag[] = { { "next", ag_next, 1 }, { "return", ag_return, 1 }, { "throw", ag_throw, 1 } }, sy[] = { { "next", sy_next, 1 }, { "return", sy_return, 1 }, { "throw", sy_throw, 1 } };
  u32 r = ctor(&c, IP(I_PROMISE)); struct Prop t; W.i[I_CPROMISE] = r; DEFS(r, s); DEFS(IP(I_PROMISE), p); DEFS(IP(I_GLOBAL), g); DEFS(IP(I_ASYNCGENERATOR), ag); DEFS(IP(I_ASYNCFROMSYNC), sy);
  constant(IP(I_PROMISE), "@@toStringTag", REF(word("Promise")), F_RO | F_HID); constant(IP(I_ASYNCGENERATOR), "@@toStringTag", REF(word("AsyncGenerator")), F_RO | F_HID);
  W.i[I_FPRESOLVE] = (u32)get(REF(r), TV(resolve)); own(rbody(r), SYM(SY_SPECIES), &t); 
  static const struct Def ct = { "Timeout", c_timer, 5, D_CTOR }, ci = { "Immediate", c_timer, 2, D_CTOR }, tt[] = { { "refresh", t_refresh, 0 }, { "unref", t_unref, 0 }, { "ref", t_ref, 0 }, { "hasRef", t_hasref, 0 }, { "close", t_close, 0 }, { "@@dispose", t_dispose, 0 }, { "@@toPrimitive", t_number, 0 } }, ti[] = { { "ref", t_ref, 0 }, { "unref", t_unref, 0 }, { "hasRef", t_hasref, 0 }, { "@@dispose", i_dispose, 0 } };
  u32 timeouts = timer_proto(&ct, tt, 7), immediates = timer_proto(&ci, ti, 4);
  s_begin(CAGE, (u32)get(REF(IP(I_PROMISE)), TV(then)), t.get, timeouts, immediates);
}
