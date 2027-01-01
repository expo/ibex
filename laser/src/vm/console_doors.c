/* Doors and tables for `console`, `process`, `performance`, the URIs and structuredClone, which are in s/show.lsr, s/console.lsr, s/clone.lsr
   and s/uri.lsr, and what only C and the system know. */
#include "vm.h"
#include "doors.h"
#include <unistd.h>
extern char **environ;

DOOR(co_log) DOOR(co_error) DOOR(co_dir) DOOR(co_group) DOOR(co_assert) DOOR(co_table) DOOR(u_inspect) DOOR(g_clone)
static JS(co_groupend) { if (ask_group(0)) ask_group(-2u); return UNDEFV; }
static JS(co_trace) { u32 at_ = args_in(n, a); FAIL; return s_co_trace(CAGE, at_, n, (u32)line_now()); }
static JS(co_time) { return s_co_time(CAGE, ARG(0)); }
static JS(co_timeend) { u32 at_ = args_in(n, a); FAIL; return s_co_lap(CAGE, at_, n, true); }
static JS(co_timelog) { u32 at_ = args_in(n, a); FAIL; return s_co_lap(CAGE, at_, n, false); }
static JS(co_count) { return s_co_count(CAGE, ARG(0), false); }
static JS(co_countreset) { return s_co_count(CAGE, ARG(0), true); }
static JS(g_encodecomp) { return s_g_encode(CAGE, ARG(0), false); }
static JS(g_encodeuri) { return s_g_encode(CAGE, ARG(0), true); }
static JS(g_decodecomp) { return s_g_decode(CAGE, ARG(0), false); }
static JS(g_decodeuri) { return s_g_decode(CAGE, ARG(0), true); }
static JS(g_escape) { return s_g_escape(CAGE, ARG(0)); }
static JS(g_unescape) { return s_g_unescape(CAGE, ARG(0)); }
static JS(so_write) { return s_written(CAGE, 1, ARG(0)); }
static JS(se_write) { return s_written(CAGE, 2, ARG(0)); }
static JS(p_hrtime) { return s_p_hrtime(CAGE, ARG(0)); }
static JS(nothing_) { return UNDEFV; }
static JS(no_entries) { return REF(list_new(0)); }
static JS(p_self) { return self; }
static JS(p_false) { return VBOOL(0); }
static JS(first_) { return ARG(0); }

/* What Laser S can't keep, as it has no variables of its own: how far groups are moved in, when the program began, its exit code, or NAN if it
   has said none, and four objects. Two are the functions that `inspect` hands to the program, which are the same ones each time, and two say how
   often something was counted and since when a time runs. They stay because a list with them stands in the registry of symbols, under a key that
   is no text. So no program can ask for it. */
static u32 group, INSPECT, STYLIZE, LABELS[2]; static u64 START; static f64 EXIT = NAN;
__attribute__((constructor)) static void started(void) { START = ask_clock(); }   // before all else: a compiled program can ask for the time before there is a console
__attribute__((visibility("hidden"))) u32 ask_labels(u32 times) { return LABELS[times]; }
__attribute__((visibility("hidden"))) u32 ask_group(u32 by) { return group += by; }
__attribute__((visibility("hidden"))) u64 inspect_door(void) { return REF(INSPECT); }
__attribute__((visibility("hidden"))) u64 text_door(void) { return REF(STYLIZE); }
bool grouped(void) { return group; }
/* For structuredClone: what `transfer` does at the end. If a getter
   has taken the memory away already, the copy is one without any, as in Node. */
__attribute__((visibility("hidden"))) void ask_hand_over(S_Cage *m, u32 from, u32 to) {
  if (GONE(from)) { detach(to); FAIL_VOID; BUF(to)->data = to + 24; return; }
  if (BUF(from)->len == BUF(to)->len) memcpy(H + BUF(to)->data, H + BUF(from)->data, BUF(to)->len);
  detach(from);
}

/* For the rest of C, with the names and results of vm.h. A message is read soon after, so a few places by turns are enough. */
u32 inspect(u64 v) { u32 at_ = args_in(1, &v); FAIL0; return (u32)s_u_inspect(CAGE, UNDEFV, at_, 1, 0); }
const char *show(u64 v) { static u8 out[8][480]; static u32 k; u8 *b = out[k++ & 7]; s_show(CAGE, v, b); return (char *)b; }
const char *kind_of(u64 v) { static u8 out[4][120]; static u32 k; u8 *b = out[k++ & 3]; s_kind_of(CAGE, v, b); return (char *)b; }
void print_str(FILE *f, u32 r) { s_print_text(CAGE, f == stderr ? 2 : 1, r, false); }

/* ---- the end of a program */

/* What C says of itself, in `X.what`, is a text of C. Anything else that was thrown is shown by s_uncaught, with a little more fuel. */
static void report(void) {
  fflush(stdout);
  if (X.unwind != 1) { if (X.line) fprintf(stderr, "line %d: ", X.line); fprintf(stderr, "%s\n", X.what ? X.what : "stopped"); return; }
  int line = X.line; u64 v = caught_now(); X.fuel += 1000000; s_uncaught(CAGE, v, line > 0 ? (u32)line : 0, line == IN_PROMISE); X.unwind = 1;
}
/* The exit code. 2: the program came to something that is not supported. 4: out of fuel or time. 5, which policy.c gives:
   out of memory. 6: nobody caught that something was denied. */
int ended(void) {
  int code = X.unwind == 2 ? X.over ? 4 : 2 : X.unwind == 1 && !X.what && was_denied(X.exc) ? 6 : 1;
  if (!W.begun && X.unwind == 1) { // Only the interpreter can say what it is.
    const char *w = X.what; u64 e = X.exc; X.unwind = 0; X.what = NULL; KEEP(e); realm(); X.unwind = 1; X.what = w; X.exc = e; }
  if (!W.begun) { if (!X.unwind) return 0; report(); return code; }
  if (X.unwind == 2 && X.line == -1) return (int)dbl(X.exc);
  if (X.unwind) { report(); return code; }
  return EXIT == EXIT ? (int)EXIT : 0;
}
/* Like Node, it says at once what is wrong with a code, and keeps 32 bits of it. */
static JS(p_code) { return EXIT == EXIT ? bits(EXIT) : UNDEFV; }
static JS(p_setcode) { f64 c = s_exit_code(CAGE, ARG(0)); FAIL; EXIT = c == c ? (f64)(int)(i64)c : c; return UNDEFV; }
static JS(p_exit) { // With a sign in `X` that lets nobody catch it.
  if (n) { p_setcode(self, n, a, m); FAIL; } X.exc = bits(EXIT == EXIT ? EXIT : 0); X.unwind = 2; X.what = "exit"; X.line = -1; return UNDEFV;
}

/* ---- what the system knows: clocks, the folder, memory, the environment */

f64 perf_now(void) { return (f64)(ask_clock() - START) / 1e6; }
static JS(pf_now) { NEEDS(MAY_CLOCK); return bits(perf_now()); }
static JS(p_hrbig) { NEEDS(MAY_CLOCK); return big_from_u64(ask_clock()); }
static JS(p_uptime) { NEEDS(MAY_CLOCK); return bits((f64)(ask_clock() - START) / 1e9); }
static JS(p_cwd) { NEEDS(MAY_OS); char b[1024]; return getcwd(b, sizeof b) ? str_v8(b) : throws("Error: ENOENT: no such file or directory, uv_cwd"); }
static JS(p_memory) {
  NEEDS(MAY_OS); struct rusage u; getrusage(RUSAGE_SELF, &u); u32 o = obj_new(G_OBJ, IP(I_OBJECT), 5);
  d_add(o, REF(word("rss")), bits((f64)u.ru_maxrss)); d_add(o, REF(word("heapTotal")), bits((f64)X.hw)); d_add(o, REF(word("heapUsed")), bits(s_heap_used(CAGE)));
  d_add(o, REF(word("external")), 0); d_add(o, REF(word("arrayBuffers")), 0); return REF(o);
}
static JS(p_env) {
  if (W.i[I_ENV]) return REF(W.i[I_ENV]);
  u32 o = W.i[I_ENV] = obj_new(G_OBJ, IP(I_OBJECT), 32);
  for (char **e = environ; e && *e; e++) { char *q = strchr(*e, '='); if (q && may_see(*e, (u64)(q - *e))) d_put(o, key_text(str_new(*e, (u32)(q - *e))), REF(s_text_from(CAGE, (u8 *)q + 1, strlen(q + 1)))); }
  return REF(o);
}

/* ---- tables */

void init_console(void) {
  static const struct Def co[] = { { "log", co_log, 0 }, { "info", co_log, 0 }, { "debug", co_log, 0 }, { "error", co_error, 0 }, { "warn", co_error, 0 }, { "dir", co_dir, 0 }, { "dirxml", co_log, 0 }, { "group", co_group, 0 }, { "groupCollapsed", co_group, 0 }, { "groupEnd", co_groupend, 0 }, { "assert", co_assert, 0 }, { "time", co_time, 0 }, { "timeEnd", co_timeend, 0 }, { "timeLog", co_timelog, 0 }, { "count", co_count, 0 }, { "countReset", co_countreset, 0 }, { "trace", co_trace, 0 }, { "table", co_table, 1 }, { "clear", nothing_, 0 } },
    pf[] = { { "now", pf_now, 0 }, { "mark", nothing_, 0 }, { "measure", nothing_, 0 }, { "clearMarks", nothing_, 0 }, { "clearMeasures", nothing_, 0 }, { "getEntries", no_entries, 0 }, { "getEntriesByName", no_entries, 0 }, { "getEntriesByType", no_entries, 0 } },
    pr[] = { { "exit", p_exit, 1 }, { "nextTick", next_tick, 1 }, { "hrtime", p_hrtime, 0 }, { "uptime", p_uptime, 0 }, { "cwd", p_cwd, 0 }, { "memoryUsage", p_memory, 0 }, { "on", p_self, 2 }, { "once", p_self, 2 }, { "off", p_self, 2 }, { "removeListener", p_self, 2 }, { "emit", p_false, 1 }, { "emitWarning", nothing_, 1 }, { "env", p_env, 0, D_GET }, { "exitCode", p_code, 0, D_GET }, { "exitCode", p_setcode, 1, D_SET } },
    so[] = { { "write", so_write, 1 } }, se[] = { { "write", se_write, 1 } }, hr[] = { { "bigint", p_hrbig, 0 } },
    g[] = { { "encodeURIComponent", g_encodecomp, 1 }, { "encodeURI", g_encodeuri, 1 }, { "decodeURIComponent", g_decodecomp, 1 }, { "decodeURI", g_decodeuri, 1 }, { "escape", g_escape, 1 }, { "unescape", g_unescape, 1 }, { "structuredClone", g_clone, 1 } },
    in = { "inspect", u_inspect, 2 }, st = { "stylize", first_, 2 };
  static const char *const text[][2] = { { "platform", "darwin" }, { "arch", "arm64" }, { "version", "v24.0.0" }, { "title", "ibex5" }, { "execPath", "ibex5" } };
  u32 c = W.i[I_CONSOLE] = space("console", true); DEFS(c, co); INSPECT = nat(&in, UNDEFV); STYLIZE = nat(&st, UNDEFV);
  u32 all = list_new(4); push_v(all, REF(INSPECT)); push_v(all, REF(STYLIZE));
  for (int i = 0; i < 2; i++) push_v(all, REF(LABELS[i] = obj_new(G_OBJ, 0, 4)));
  map_add(IP(I_REGISTRY), REF(all), UNDEFV);
  u32 p = space("performance", false); DEFS(p, pf); constant(p, "timeOrigin", bits(may(MAY_CLOCK) ? date_now() : 0), 0);
  p = space("process", true); DEFS(p, pr); DEFS((u32)get(REF(p), REF(word("hrtime"))), hr); DEFS(IP(I_GLOBAL), g);
  for (u32 i = 0; i < 5; i++) constant(p, text[i][0], REF(word(text[i][1])), 0);
  constant(p, "pid", may(MAY_OS) ? bits(getpid()) : UNDEFV, 0); { u64 *k = &ENT(rbody(p))[d_find(rbody(p), TV(exitCode))].key; *k = (*k & ~FL(F_HID)) | FL(F_FIX); } u32 o = obj_new(G_OBJ, IP(I_OBJECT), 2); d_add(o, REF(word("node")), REF(word("24.0.0"))); constant(p, "versions", REF(o), 0);
  u32 l = list_new(2); push_v(l, REF(word("ibex5"))); push_v(l, REF(word("program"))); constant(p, "argv", REF(l), 0); constant(p, "execArgv", REF(list_new(0)), 0);
  for (int e = 0; e < 2; e++) { u32 s = obj_new(G_OBJ, IP(I_OBJECT), 4); if (e) DEFS(s, se); else DEFS(s, so); d_put(s, REF(word("isTTY")), VBOOL(may(MAY_PRINT) && isatty(e + 1))); d_put(s, REF(word("fd")), bits(e + 1)); d_put(s, REF(word("columns")), bits(80)); constant(p, e ? "stderr" : "stdout", REF(s), 0); }
}
