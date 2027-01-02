/* The number text of S against that of Ibex 5's C: the same characters for every number, and how long each takes. digits SEED SECONDS */
#include "old_num.h"
#include "digits.h"
#include <time.h>
static u64 s; static u64 rnd(void) { s ^= s << 13; s ^= s >> 7; s ^= s << 17; return s; }
static f64 now(void) { struct timespec t; clock_gettime(CLOCK_THREAD_CPUTIME_ID, &t); return t.tv_sec + t.tv_nsec / 1e9; }
static f64 some(int kind) { u64 r = rnd(); f64 x; switch (kind) {
  case 0: memcpy(&x, &r, 8); return x;                                       /* any bits */
  case 1: return (f64)(i64)(r >> (r & 63)) * (r & 64 ? -1 : 1);              /* whole ones of every size */
  case 2: return (f64)(r >> 40) / 100;                                        /* prices */
  case 3: return (f64)(r >> 11) * 0x1p-53;                                    /* Math.random() */
  default: return ldexp((f64)(1 + (r & 3)), (int)(r >> 8) % 1070) ; } }       /* near powers of two */
int main(int c, char **v) {
  s = strtoull(v[1], 0, 10) * 0x9E3779B97F4A7C15ull | 1; f64 end = now() + atof(v[2]); u64 n = 0, bad = 0; char a[64], b[64];
  while (now() < end) for (int i = 0; i < 200000; i++, n++) { f64 x = some(i % 5); int k = num_text(x, a); u32 m = s_num_text(x, (u8 *)b);
    if ((u32)k != m || memcmp(a, b, m)) { if (bad++ < 5) printf("%.17g: C %.*s, S %.*s\n", x, k, a, (int)m, b); } }
  printf("seed %s: %llu numbers, %llu differ\n", v[1], (unsigned long long)n, (unsigned long long)bad);
  if (atoi(v[1]) == 1) { static f64 xs[4096]; const char *names[] = { "any bits", "whole", "prices", "random()", "near powers" };
    for (int kind = 0; kind < 5; kind++) { for (int i = 0; i < 4096; i++) xs[i] = some(kind); f64 best[2] = { 1e9, 1e9 }; u64 sum = 0;
      for (int round = 0; round < 60; round++) for (int w = 0; w < 2; w++) { f64 t = now(); for (int i = 0; i < 4096; i++) sum += w ? s_num_text(xs[i], (u8 *)b) : (u32)num_text(xs[i], a); t = now() - t; if (t < best[w]) best[w] = t; }
      printf("%-12s C %5.1f ns  S %5.1f ns  S/C %.2f  (%llu)\n", names[kind], best[0] / 4096e-9, best[1] / 4096e-9, best[1] / best[0], (unsigned long long)sum % 10); } }
  return bad != 0; }
