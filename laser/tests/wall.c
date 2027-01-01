// Is what lies behind the heap closed to everybody? cc -w -Wl,-undefined,dynamic_lookup -Isrc/vm -I<a folder vm-* that a compiler has made> tests/wall.c && ./a.out: three are stopped, four are not.
#include <stdio.h>
#include <signal.h>
#include <setjmp.h>
#include "rt.h"
static sigjmp_buf b; static void hit(int s) { siglongjmp(b, s); }
int main(void) { signal(SIGBUS, hit); signal(SIGSEGV, hit); u64 at[] = {HEAP_AT + 8192, HEAP_AT + HEAP_ENDS - 8, HEAP_AT + HEAP_ENDS, HEAP_AT + (17ull << 30), HEAP_AT + sizeof(S_Heap) - 8, (u64)&CAGE->gc, (u64)&CAGE->roots[0]};
  const char *n[] = {"heap", "end of heap", "wall begins", "in the wall", "wall ends", "marks", "roots"};
  for (int i = 0; i < 7; i++) { int s = sigsetjmp(b, 1); if (!s) { volatile u64 x = *(volatile u64 *)at[i]; (void)x; } printf("%s: %s\n", n[i], s ? "stopped" : "readable"); } }
