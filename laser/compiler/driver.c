// What driver.lsr needs of the system, and the parser, which is a program of its own. See commands.lsr for what each function does.
#ifndef __APPLE__
#define _GNU_SOURCE
#include <pthread.h>
#endif
#include <errno.h>
#include <fcntl.h>
#include <ftw.h>
#include <limits.h>
#ifdef __APPLE__
#include <mach-o/dyld.h>
#endif
#include <spawn.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>
#include "driver.h"
extern char **environ;
#define NOTHING UINT64_MAX
#define NAME(to, p, n) char to[PATH_MAX]; if (!name(to, p, n)) // what lies in Laser S has no 0 at its end
static bool name(char *to, const uint8_t *p, size_t n) { if (n >= PATH_MAX || memchr(p, 0, n)) return false; memcpy(to, p, n); to[n] = 0; return true; }

uint64_t sys_size(const uint8_t *p, uint32_t n) { struct stat s; NAME(f, p, n) return NOTHING; return stat(f, &s) || S_ISDIR(s.st_mode) ? NOTHING : (uint64_t)s.st_size; }
bool sys_read(const uint8_t *p, uint32_t n, uint8_t *to, uint32_t many) {
  NAME(f, p, n) return false; int d = open(f, O_RDONLY | O_CLOEXEC); if (d < 0) return false; size_t at = 0;
  while (at < many) { ssize_t k = read(d, to + at, many - at < 1 << 30 ? many - at : 1 << 30); if (k < 0 && errno == EINTR) continue; if (k <= 0) break; at += (size_t)k; }
  close(d); return at == many;
}
bool sys_write(const uint8_t *p, uint32_t n, const uint8_t *from, uint32_t many) {
  NAME(f, p, n) return false; char t[PATH_MAX]; if (snprintf(t, sizeof t, "%s.%d", f, getpid()) >= (int)sizeof t) return false;
  int d = open(t, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0666); if (d < 0) return false; size_t at = 0;
  while (at < many) { ssize_t k = write(d, from + at, many - at < 1 << 30 ? many - at : 1 << 30); if (k < 0 && errno == EINTR) continue; if (k <= 0) break; at += (size_t)k; }
  if (close(d) || at < many || rename(t, f)) { unlink(t); return false; } return true;
}
bool sys_folder(const uint8_t *p, uint32_t n) {
  NAME(f, p, n) return false;
  for (char *c = f + 1; ; c++) if (*c == '/' || !*c) { char was = *c; *c = 0; if (mkdir(f, 0777) && errno != EEXIST) return false; if (!(*c = was)) break; }
  struct stat s; return !stat(f, &s) && S_ISDIR(s.st_mode);
}
static int gone(const char *f, const struct stat *s, int k, struct FTW *w) { (void)s; (void)k; (void)w; return remove(f), 0; }
void sys_remove(const uint8_t *p, uint32_t n) { NAME(f, p, n) return; if (*f) nftw(f, gone, 32, FTW_DEPTH | FTW_PHYS); }
bool sys_move(const uint8_t *p, uint32_t n, const uint8_t *q, uint32_t m) { NAME(f, p, n) return false; NAME(t, q, m) return false; return !rename(f, t); }
uint32_t sys_whole(const uint8_t *p, uint32_t n, uint8_t *to, uint32_t many) {
  NAME(f, p, n) return 0; char w[PATH_MAX]; if (!realpath(f, w) || strlen(w) > many) return 0; memcpy(to, w, strlen(w)); return (uint32_t)strlen(w);
}
uint64_t sys_known(const uint8_t *p, uint32_t n) { NAME(f, p, n) return NOTHING; const char *v = getenv(f); return v ? strlen(v) : NOTHING; }
void sys_get(const uint8_t *p, uint32_t n, uint8_t *to, uint32_t many) { NAME(f, p, n) return; const char *v = getenv(f); if (v) memcpy(to, v, strnlen(v, many)); }
static char **list(const uint8_t *p, size_t n, char **more) { // the texts, which end with 0 each, and then those in `more`
  size_t k = 0, m = 0; for (size_t i = 0; i < n; i++) k += !p[i]; while (more && more[m]) m++;
  char **l = malloc((k + m + 1) * sizeof *l), *t = malloc(n + 1); if (!l || !t) abort(); memcpy(t, p, n); k = 0;
  for (size_t i = 0; i < n; i += strlen(t + i) + 1) l[k++] = t + i;
  for (size_t i = 0; i < m; i++) { size_t j = 0; for (; j < k; j++) { size_t e = strcspn(more[i], "="); if (!strncmp(l[j], more[i], e + 1)) break; } if (j == k) l[k++] = more[i]; } // what is set anew counts
  l[k] = NULL; return l; // it lives as long as this process, which is over soon
}
int32_t sys_start(const uint8_t *words, uint32_t n, const uint8_t *sets, uint32_t m, const uint8_t *folder, uint32_t k) {
  NAME(at, folder, k) return -1; char **a = list(words, n, NULL), **e = list(sets, m, environ); if (!a[0]) return -1;
  posix_spawn_file_actions_t does; posix_spawn_file_actions_init(&does); if (*at) posix_spawn_file_actions_addchdir_np(&does, at);
  pid_t id; int bad = posix_spawnp(&id, a[0], &does, NULL, a, e); posix_spawn_file_actions_destroy(&does); free(a); free(e); return bad ? -1 : id;
}
int32_t sys_end(int32_t id) { int s; while (waitpid(id, &s, 0) < 0) if (errno != EINTR) return 134; return WIFEXITED(s) ? WEXITSTATUS(s) : 128 + WTERMSIG(s); }
void sys_say(const uint8_t *p, uint32_t n) { fwrite(p, 1, n, stderr); }
uint32_t sys_id(void) { return (uint32_t)getpid(); }
uint32_t sys_kind(void) {
#ifdef __APPLE__
  return 0;
#elif defined __aarch64__
  return 1;
#else
  return 2;
#endif
}

// ---- the parser: its answer waits here until driver.lsr has room for it
bool front_of(const uint8_t *source, size_t n, const uint8_t *name, size_t m, uint32_t flags, uint8_t **to, size_t *many); // what it makes, or for WHICH the files that it names
#define WHICH UINT32_MAX
static struct { uint8_t *p; size_t n; bool ok; } answer;
uint64_t front_makes(const uint8_t *source, uint32_t n, const uint8_t *file, uint32_t m, uint32_t flags) { answer.ok = front_of(source, n, file, m, flags, &answer.p, &answer.n); return answer.n; }
uint64_t front_names(const uint8_t *source, uint32_t n, const uint8_t *file, uint32_t m) { return front_makes(source, n, file, m, WHICH); }
bool front_gives(uint8_t *to, uint32_t n) { if (n != answer.n) abort(); memcpy(to, answer.p, n); free(answer.p); answer.p = NULL; return answer.ok; }

static int work(int n, char **a) {
  char home[PATH_MAX];
#ifdef __APPLE__
  char me[PATH_MAX]; uint32_t room = sizeof me; bool known = !_NSGetExecutablePath(me, &room) && realpath(me, home);
#else
  bool known = realpath("/proc/self/exe", home);
#endif
  if (!known) { fputs("where am I?\n", stderr); return 2; }
  *strrchr(home, '/') = 0; size_t many = 0; for (int i = 1; i < n; i++) many += strlen(a[i]) + 1;
  uint8_t *all = malloc(many + 1); if (!all) abort(); size_t at = 0; for (int i = 1; i < n; i++) { size_t k = strlen(a[i]) + 1; memcpy(all + at, a[i], k); at += k; }
  return drive((const uint8_t *)home, strlen(home), all, at);
}
#ifdef __APPLE__
int main(int n, char **a) { return work(n, a); } // driver.sh says how large its stack is
#else
// The compiler goes down into what it reads as deep as that is nested. Elsewhere only a thread can say how much stack that may take
static struct { int n, gives; char **a; } given;
static void *there(void *x) { (void)x; given.gives = work(given.n, given.a); return NULL; }
int main(int n, char **a) {
  pthread_t t; pthread_attr_t how; given.n = n; given.a = a;
  if (pthread_attr_init(&how) || pthread_attr_setstacksize(&how, 0x20000000) || pthread_create(&t, &how, there, NULL) || pthread_join(t, NULL)) { fputs("no room for a stack of 512 MB\n", stderr); return 2; }
  return given.gives;
}
#endif
