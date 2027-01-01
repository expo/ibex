/* Runs a program that the compiler has written down as bytecode, without any compiled code. */
#define MAIN 1
#include "vm.h"
#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>
static u64 size_of(u32 r) { return 0; }
static void trace(u32 r) {}
static void mark_globals(void) {}

int main(int argc, char **argv) {
  if (argc < 2) { fprintf(stderr, "which program?\n"); return 2; }
  int f = open(argv[1], O_RDONLY); struct stat s;
  if (f < 0 || fstat(f, &s)) { perror(argv[1]); return 2; }
  const u8 *b = mmap(NULL, (u64)s.st_size, PROT_READ, MAP_PRIVATE, f, 0);
  if (b == MAP_FAILED || !load(b, (u64)s.st_size)) { fprintf(stderr, "%s is not a program\n", argv[1]); return 2; }
  const struct Blob *h = (const void *)b;
  if (!boot(b + h->at[B_IMAGE][0], h->at[B_IMAGE][1])) return 3;
  settle(); kinds();
  X.broken = 1;
  limits();
  realm();
  if (argc == 5 && !strcmp(argv[2], "--patterns")) { write_patterns(argv[3], argv[4]); return 0; }
#ifdef REC
  rec_start();
#endif
  if (!X.unwind) run_fn(0, 0, UNDEFV, 0, NULL);
  int code = finish_up();
  if (getenv("RTSTAT")) stats();
  if (getenv("LOOPS")) loops_out();
  return code;
}
