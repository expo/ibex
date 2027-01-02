/* What a program may do and how much it gets is in s/limits.lsr. Here is what comes from the system: the environment, the clock that runs out, signals, and the end of the program.
   All of this is always there; the policy that a program was compiled with only says how far it goes. */
#include "vm.h"
#include <signal.h>
#include <sys/time.h>
#include <unistd.h>
#define D __attribute__((visibility("hidden")))

/* A signal can come between any two instructions and changes these, so they are variables of C. */
volatile u32 MAY = ~0u;
static u32 TAKEN; // What was granted at first and then taken away.
static volatile sig_atomic_t STOP;
D u32 stopping(void) { return (u32)STOP; }
D u32 powers_now(void) { return MAY; }
D u32 powers_taken(void) { return TAKEN; }
#define POLICY (*P.policy)
/* Whether a program may see this variable of the environment. The names stand behind the policy. */
bool may_see(const char *name, u64 n) { const char *l = (const char *)(P.policy + 1); return may(MAY_ENV) || s_in_list((const u8 *)l, strlen(l), (const u8 *)name, n); }

/* ---- the end of the program */

#if defined SHOW || defined DOING /* What it was doing when memory ran out. */
#include <execinfo.h>
static void doing(void) {
  void *l[40]; backtrace_symbols_fd(l, backtrace(l, 40), 2);
  fprintf(stderr, "line %u, ", line_now()); fprintf(stderr, "nogc %u gc %u hw %u side %llu cap %llu fuel %lld spare %lld since %llu limit %llu\n", (u32)X.nogc, (u32)X.gc, (u32)X.hw, (unsigned long long)X.side, (unsigned long long)X.cap, (long long)X.fuel, (long long)X.spare, (unsigned long long)X.since, (unsigned long long)X.limit);
}
#else
#define doing()
#endif
u32 no_memory(void) { fflush(stdout); doing(); fprintf(stderr, "out of memory\n"); fflush(stderr); _exit(5); }

/* These stay as they are, so `what` in struct Run can lead to them. Compiled code calls this. */
const char *over_why(void) { return X.over == S_OVER_TIME ? "out of time" : X.over == S_OVER_STOP ? "stopped by the host" : "out of fuel"; }
D void end_program(S_Cage *m) { leave(line_now(), over_why()); }

/* ---- fuel: the names that compiled code calls. They leave nearly all registers as they are, which only C can say of a function */

i64 fuel_given;
_Static_assert(PORTION == S_PORTION, "s/limits.lsr");
bool refuel(void) { return s_refuel(CAGE); }
i64 refill(i64 left) { X.fuel = left; s_refuel(CAGE); return X.fuel; }
i64 more_turns(i64 left) { return s_more_turns(CAGE, left); }
i64 fuel_for(i64 k) { return s_fuel_for(CAGE, k); }
bool spare_for(i64 k) { return s_spare_for(CAGE, k); }
void give_back(void) { s_give_back(CAGE); }
#ifdef LATE
/* A loop of the program goes round while a collection is due and nothing forbids it. That is as it should be for a while, as
   compiled loops only look when their fuel is used up (more_turns), and for as long as nothing more is taken from the heap. It
   isn't if it happens again and again and far more is taken than what made it due: then no turn of this loop ever looks. */
#ifndef LATE_TURNS
#define LATE_TURNS 32 // Small objects take 64 KB at once, so that is as much as the 2 MB below.
#endif
#ifndef LATE_BYTES
#define LATE_BYTES (X.limit + (1u << 20))
#endif
void late(u32 at) {
  static u64 runs, had, most; static u32 again;
  if (runs != X.runs || X.since < had) { runs = X.runs; had = X.since; again = 0; return; }
  if (X.since == had) return;
  had = X.since; again++;
  u64 over = X.since > X.limit ? X.since - X.limit : 0; const char *f;
  // For the limits themselves: how near a program comes to them, in hundredths of what is allowed.
  if (again >= LATE_TURNS && over * 100 / LATE_BYTES > most && (f = getenv("LATE_SAID"))) { most = over * 100 / LATE_BYTES; FILE *o = fopen(f, "a"); if (o) { fprintf(o, "%llu %u %u %llu %llu\n", (unsigned long long)most, at, again, (unsigned long long)over, (unsigned long long)X.limit); fclose(o); } }
  if (again < LATE_TURNS || over < LATE_BYTES) return;
  fflush(stdout); fprintf(stderr, "line %u: this loop goes round and round, and the collection that has been due for %.0f MB doesn't come\n", at, (f64)over / 1e6); fflush(stderr); _exit(7);
}
#endif

/* ---- signals, and the environment */

static void again_in(u64 ms) { struct itimerval t = { {0, 0}, { (time_t)(ms / 1000), (suseconds_t)(ms % 1000 * 1000) } }; setitimer(ITIMER_REAL, &t, NULL); }
static void stop_soon(int why) { STOP = why; X.gc = 1; }
/* What does not stop by itself soon after, because it is in the middle of one long operation, is ended from here. */
static void on_time(int s) { (void)s; if (STOP) { static const char m[] = "out of time\n"; (void)!write(2, m, sizeof m - 1); _exit(4); } stop_soon(S_OVER_TIME); again_in(250); }
/* The host wants the program to end. */
static void on_stop(int s) { (void)s; if (!STOP) { stop_soon(S_OVER_STOP); again_in(250); } }
/* Takes effect with the next call to the host, wherever that comes from. */
static u32 at_signal;
static void on_revoke(int s) { (void)s; TAKEN |= MAY & at_signal; MAY &= ~at_signal; }
static u64 at_most(const char *name, u64 most) { const char *e = getenv(name); return e ? s_at_most((const u8 *)e, strlen(e), most) : most; }
static u32 powers_in(const char *e) { return s_powers_in((const u8 *)e, strlen(e)); }
void limits(void) {
  const char *e = getenv("IBEX_DENY"); MAY = POLICY.may & ~(e ? powers_in(e) : 0);
  if ((e = getenv("IBEX_REVOKE_ON_USR2"))) { at_signal = powers_in(e); signal(SIGUSR2, on_revoke); }
#ifdef REC /* A training run collects nothing. With the limit of the program it would end early, and what comes later would count as never seen. */
  u64 memory = UINT64_MAX;
#else
  u64 memory = at_most("IBEX_MAX_HEAP_MB", POLICY.memory);
#endif
  fuel_given = s_limits(CAGE, memory, at_most("FUEL", at_most("IBEX_FUEL", POLICY.fuel)), !POLICY.open || getenv("IBEX_LOCK"));
  signal(SIGTERM, on_stop);
  u64 ms = at_most("IBEX_TIMEOUT_MS", POLICY.ms ? POLICY.ms : UINT64_MAX); if (ms != UINT64_MAX) { signal(SIGALRM, on_time); again_in(ms ? ms : 1); }
}
