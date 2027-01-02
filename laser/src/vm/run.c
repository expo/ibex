/* What is left to C of running a program: messages with a format, the functions of C that it calls and the ones that the compiler has written for its loops, and the names that compiled code calls. The loop
   itself is s/loop.lsr. */
#include "vm.h"
#include "doors.h"
#include <stdarg.h>

/* ---- errors. The rest of them is in s/errors.lsr */

/* Something that a program can catch. The error object is only made when it does. The format is as for printf, which is why this is C. Nearly all have
   nothing in them but %s, and those are put together here, as vsnprintf takes longer than all else that is done for an error. */
u64 throws(const char *fmt, ...) {
  if (X.unwind) return UNDEFV;
  static char b[600]; char *to = b, *end = b + sizeof b - 1; const char *f = fmt; va_list l; va_start(l, fmt);
  for (; *f && to < end; f++) {
    if (*f != '%') { *to++ = *f; continue; }
    if (*++f != 's') break;
    const char *s = va_arg(l, const char *); size_t n = strlen(s), most = (size_t)(end - to); if (n > most) n = most; memcpy(to, s, n); to += n;
  }
  *to = 0; va_end(l);
  if (*f && to < end) { va_start(l, fmt); vsnprintf(b, sizeof b, fmt, l); va_end(l); }
  X.unwind = 1; X.line = line_now(); X.what = b; X.exc = UNDEFV;
  return UNDEFV;
}
/* Something that is not written yet. It ends the program. */
u64 lacks(const char *fmt, ...) {
  if (X.unwind) return UNDEFV;
  static char b[300] = "not supported: "; va_list l; va_start(l, fmt); vsnprintf(b + 15, sizeof b - 15, fmt, l); va_end(l);
  leave(line_now(), b);
  return UNDEFV;
}
/* ---- for looking at programs, with -DCOUNT: how often compiled code gave up at each place, went by way of something unknown there, or made an object without a form */

#ifdef COUNT
static struct Count { const char *what; u32 pc; u64 n; } counts[1 << 14];
static void counts_out(void) { for (u32 i = 0; i < 1 << 14; i++) if (counts[i].n >= 100) fprintf(stderr, "%llu %s line %d\n", (unsigned long long)counts[i].n, counts[i].what, line_at(counts[i].pc)); }
static void count(const char *what, u32 pc) {
  static bool on; if (!on) { on = true; atexit(counts_out); }
  for (u32 k = 0, i = pc * 7 + (u32)(u64)what; k < 1 << 14; k++, i++) { struct Count *c = &counts[i & ((1 << 14) - 1)]; if (!c->n || (c->pc == pc && c->what == what)) { *c = (struct Count){ what, pc, c->n + 1 }; return; } }
}
void quick_at(u32 site) { count("unknown", P.sites[site].pc); }
void left_at(void) { count("gave up", P.sites[X.site].pc); }
void stepped_at(void) { count("stepped", P.sites[X.site].pc); }
void called_at(u64 f, u32 site) { if (is_ref(f) && f > NULLV && KT[HDR((u32)f)].what == K_NATIVE) count(NAT((u32)f)->def->name, P.sites[site].pc); }
void alone_at(u32 fn) { count("no copy took the arguments", P.fns[fn].entry); }
void made_plain(const char *why) { count(why, X.pc); }
#endif

/* ---- the names that compiled code calls: one line each that leads to Laser S. HINT and DICTS are variables that it looks at itself, before it asks */

_Static_assert(sizeof(struct Cache) == 24, "fn cache in code.rs");
bool gaps(u32 r) { return s_gaps(CAGE, r); }
bool q_hasp(u64 o, u32 name, u64 *x) { return s_q_hasp(CAGE, o, name, x); }
bool q_private(u64 o, u32 name, u32 brand, u64 *x) { return s_q_private(CAGE, o, name, brand, x); }
u32 list_on(u64 t, u32 l, i64 i) { return s_list_on(CAGE, t, l, i); }
u32 HINT; u8 *DICTS;
bool q_still(u64 v, u64 name, u64 *x) { *x = VBOOL(1); return s_q_still(CAGE, v, name, &HINT); }

/* ---- functions of C, by their address: what is built in, and the loops of the program that the compiler has made into functions */

u64 native(S_Cage *m, u32 f, u64 self, u32 k, u32 args) { if (UNLIKELY(deep())) return UNDEFV; W.newt = UNDEFV; W.fn = f; return NAT(f)->def->fn(self, k, (u64 *)(H + args), NULL); }
/* What became of the loops: s/fast.lsr. With LOOPS=1, to the standard error output. */
void loops_out(void) {
  #define LOOPNAME(x) #x,
  static const char *const N[] = { OPS(LOOPNAME) }; const u32 *f = (const u32 *)(H + 0xF7F00000ull);
  fprintf(stderr, "loops: %u with a plan, %u without, %u bytes\n", f[0], f[2], f[1]);
  for (u32 i = 0; i < f[0] && i < 255; i++) { const u32 *l = f + 32 + i * 32; fprintf(stderr, "  line %d: %u times, %lld turns, refused %u, %u things to look at, plan %u\n", line_at((l[7] - (u32)CODE_AT) / 2 + 1), l[8], *(const long long *)(l + 12), l[9], l[4], l[10]); if (l[16]) fprintf(stderr, "    many turns at once, %u times\n", *(const u32 *)(H + l[16] + 228)); }
  if (atoi(getenv("LOOPS")) > 1) for (u32 i = 0; i < f[0] && i < 255; i++) { /* the operations of each plan, by their numbers in s/fast.lsr */
    const u32 *l = f + 32 + i * 32; fprintf(stderr, "plan %u, line %d, from %u to %u\n", i, line_at((l[7] - (u32)CODE_AT) / 2 + 1), (l[6] - (u32)CODE_AT) / 2, (l[7] - (u32)CODE_AT) / 2);
    for (u32 o = l[0]; o < l[2 - 1 + 1]; o += 16) { const u8 *q = H + o; if (!q[0] && !q[1] && !*(const u32 *)(q + 4) && o > l[0] && !q[-16]) break; fprintf(stderr, "  %4u: %3u %3u %3u %3u  %d %lld\n", (o - l[0]) / 16, q[0], q[1], q[2], q[3], *(const u32 *)(q + 4) > 0xF0000000u ? (int)((*(const u32 *)(q + 4) - l[0]) / 16) : *(const int *)(q + 4), *(const u64 *)(q + 8) >> 28 == 15 ? (long long)(*(const u64 *)(q + 8) - l[0]) / 16 : *(const long long *)(q + 8)); }
  }
  for (u32 i = 0; i < f[2] && i < 400; i++) { const u32 *l = f + 0x2040 + i * 2; fprintf(stderr, "  line %d: none, %s %s in line %d\n", line_at((l[0] - (u32)CODE_AT) / 2 + 1), l[0] & 1 ? "too much for one plan at" : l[1] & 1 ? "still undecided at" : "it never gets to its end. Last:", N[*(const u8 *)(H + (l[1] & ~1u))], line_at((l[1] - (u32)CODE_AT) / 2 + 1)); }
}
/* Where the program goes on after a throw: its table lies outside of the cage. */
__attribute__((visibility("hidden"))) u32 ask_handler(const S_Cage *m, u32 at) { return s_handler((const S_Handler *)P.handlers, P.nhandlers, at); }
/* Compiled code for a loop whose head is at `to`. It can give up in turn, and says then what the registers are and where this goes on. */
u64 ask_loop(S_Cage *m, u32 to, u32 base, u32 *at) {
  const u64 on = 0xFFFC000000000001ull; /* BACK in s/loop.lsr */
  u64 *R = (u64 *)(H + base), *v = X.vsp, y; u32 i = P.nloops ? s_loop_at(CAGE, (u32)((const u16 *)(H + to) - P.code), base) : 0; if (!i) return on;
  i64 had = FUEL_LEFT; X.back = 0; y = P.loops[i - 1].run(R, P.loops[i - 1].at); X.vsp = v;
  if (!X.back) { if (X.unwind == 3) { X.unwind = 0; y = X.result; } if (X.unwind) *at = 0; return y; } // what it throws, nothing in this function catches
  s_loop_gave(CAGE, i, (u64)(had - FUEL_LEFT));
  const struct Site *s = &P.sites[X.site]; X.back = 0; X.hands++;
  for (u32 k = 0; k < s->n; k++) R[P.regs[s->regs + k]] = P.save[k];
  *at = (u32)(uintptr_t)(P.code + s->pc) - (X.unwind ? 4 : 0); return on;
}
