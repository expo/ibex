/* The names of properties, and what the collector has to know of objects. All else about objects is in s/objects.lsr, s/elements.lsr and s/defining.lsr. */
#include <stdio.h>
#include <unistd.h>
#include "vm.h"

struct Prog P;
struct Kind *KT;
const u8 TASIZE[] = { 1, 1, 1, 2, 2, 4, 4, 4, 8, 8, 8, 2 }, MSIZE[] = { 0, 4, 4, 8, 8, 8, 1, 4, 8, 4, 4, 4, 4 };

/* The program's own texts lie outside of the cage: s/names_of.lsr asks for them when somebody wants the first name. */
void ask_first_names(S_Cage *m, u32 more) { s_names_first(m, P.strings, P.nstrings, more); }

/* ---- the collector's view of the objects that only the interpreter makes */

u32 LOST;
/* A buffer whose memory has gone while nothing could be collected, until the next collection. */
static u32 GOING;
void going(u32 b) {
  if (GOING && GOING != b) { lacks("taking the memory from two buffers with several views within one operation"); return; }
  LOST = b; s_seek_views(CAGE, (u32)(uintptr_t)P.fns, b, (u32)(X.sp - ROOTS)); LOST = 0; GOING = b; X.gc = 1;
}

_Static_assert(sizeof(struct Kind) == sizeof(S_Kind) && offsetof(struct Kind, known) == offsetof(S_Kind, known) && offsetof(struct Kind, row) == offsetof(S_Kind, row) && sizeof(struct Fn) == 64, "Kind and Fn in s/heap.lsr");
/* At the end of a program, which may not have collected anything since. */
void all_gone(void) { if (GOING && !X.unwind) collect(); }
SPARES __attribute__((cold)) void collect(void) {
  const u32 last = GOING;
  if (UNLIKELY(last)) {
    const u32 b = LOST; LOST = last; GOING = 0; MK->found = 0; collect(); LOST = b;
    if (MK->found) { fflush(stdout); fprintf(stderr, "line %d: not supported: taking the memory from a view that only compiled code had\n", line_now()); fflush(stderr); _exit(2); }
    if (!b) return;
  }
  s_collect(CAGE, (u32)(uintptr_t)P.fns, LOST, (u32)(X.sp - ROOTS), GC_MIN, GC_GROW);
#ifdef REC /* Only to find the views of a buffer. The notes know objects by their places, so nothing may come where another one was. */
  memset(LINES, 1, X.hw >> LINE);
#endif
#if GC == 2 && !defined TRIED /* A tried build has closed it. */
  for (u64 i = 0; i < X.hw >> LINE; i++) if (!LINES[i]) memset(H + (i << LINE), 0xDD, 128);
#endif
}

#ifdef CLEARTIME
u64 clear_t, clear_n;
#endif
