/* What Laser S can't say itself, and s/runtime.lsr asks for: the address of a frame, the clocks and streams of the system, its library, and what rt.h has for compiled programs, so that there is one of it.
   Nothing in here runs anything of the program. */
#include "vm.h"
#include <time.h>
#define D __attribute__((visibility("hidden")))

/* ---- the stack of C: where a frame lies, no other language says */
D bool ask_deep(S_Cage *m) { return deep(); }
D bool ask_near_stack(const S_Cage *m) { return deep_soon(); }

/* ---- `s_led` and `s_loosen`, by way of C: no inline function of Laser S may come back to itself, and on paper these two do, by way of a list that they fill */
D u32 ask_led(S_Cage *m, u32 r) { return s_led(m, r); }
D u32 ask_loosen(S_Cage *m, u32 r) { return s_loosen(m, r); }

/* ---- where the arguments of a built-in function lie in the heap, for DOOR in doors.h: they come as an address of C. Those that lie elsewhere are put on the stack of values first, and whoever calls the
   function takes them off again. This runs before each of these functions, so it stays in line there. */
D __attribute__((cold, noinline)) u32 args_kept(u32 n, const u64 *a) {
  if (X.vsp + n > VS_END) { throws("RangeError: Maximum call stack size exceeded"); return 0; }
  u64 *v = X.vsp; memcpy(v, a, 8ull * n); X.vsp += n; return (u32)((u64)v - (u64)H);
}
D u32 args_in(u32 n, const u64 *a) {
  u64 at = (u64)a - (u64)H; if (LIKELY(at < sizeof(S_Heap)) || !n) return n ? (u32)at : 0;
  u64 *v = X.vsp;
  if (LIKELY(n <= 4 && v + n <= VS_END)) {
    v[0] = a[0]; if (n > 1) v[1] = a[1]; if (n > 2) { v[2] = a[2]; if (n > 3) v[3] = a[3]; }
    X.vsp = v + n; return (u32)((u64)v - (u64)H);
  }
  return args_kept(n, a);
}

/* ---- texts and lists: rt.h has these for compiled programs, which have them in line */
D u32 ask_text_new(S_Cage *m, const u8 *p, u32 n) { return str_new((const char *)p, n); }
D u32 ask_text16(S_Cage *m, const u16 *p, u32 n) { return str_of16(p, n); }
D u32 ask_part(S_Cage *m, u32 s, u32 from, u32 to) { return str_sub(s, from, to); }
D u32 ask_join(S_Cage *m, u32 s, u32 t) { return str_cat2(s, t); }
D u32 ask_cat_all(S_Cage *m, const u32 *l, u32 n) { return str_cat((int)n, l); }
D u32 ask_joined(S_Cage *m, u32 s, u32 len, u32 t, u32 own) { return str_join(s, len, t, own); }
D void ask_room(S_Cage *m, u32 l, u32 need, u32 size) { grow(l, need, size); }

/* ---- what lies in the memory of C: the name in a table of functions, and the text that `X.what` leads to when the program ends */
D u32 ask_running(const S_Cage *m, u8 *to, u32 room) { const char *s = NAT(W.fn)->def->name; u32 n = (u32)strlen(s); if (n > room) n = room; memcpy(to, s, n); return n; }
D void ask_lacks(S_Cage *m, const u8 *p, u32 n) { lacks("%.*s", (int)n, p); }

/* ---- what only the system knows */
D void ask_write(u32 which, const u8 *p, u32 n) {
  // As putc_unlocked does it: straight into the memory of the stream, as long as there is room.
  FILE *f = which == 2 ? stderr : stdout; if (which == 2) fflush(stdout);
#ifdef __APPLE__
  if (LIKELY(f->_w > 0 && (u32)f->_w > n)) { memcpy(f->_p, p, n); f->_p += n; f->_w -= (int)n; return; }
#endif
  fwrite(p, 1, n, f);
}
D u64 ask_clock(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return (u64)t.tv_sec * 1000000000 + (u64)t.tv_nsec; } // in billionths of a second
f64 date_now(void) { struct timespec t; clock_gettime(CLOCK_REALTIME, &t); return (f64)t.tv_sec * 1000 + (f64)(t.tv_nsec / 1000000); } // the time of day. Whoever asks looks at MAY_CLOCK first
f64 math_rand(void);
D f64 ask_rand(void) { return math_rand(); }
D f64 ask_math2(u32 which, f64 x, f64 y) { return which == 1 ? pow(x, y) : fmod(x, y); }
