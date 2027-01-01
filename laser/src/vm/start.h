/* The start and the end of a program with compiled code. The bytecode is part of the file. */
#ifndef PROGRAM_BIN
#define PROGRAM_BIN "program.bin"
#endif
// Stands for what is in that file. The linker keeps compiled code by its text, and would otherwise use an old program or policy again.
#ifndef PROGRAM_MARK
#define PROGRAM_MARK ""
#endif
#ifdef __APPLE__
__asm__(".section __TEXT,__const\n.p2align 4\n.globl _program_bin\n_program_bin:\n.incbin \"" PROGRAM_BIN "\" // " PROGRAM_MARK "\n.text\n");
#else
__asm__(".section .rodata\n.p2align 4\n.globl program_bin\nprogram_bin:\n.incbin \"" PROGRAM_BIN "\" // " PROGRAM_MARK "\n.text\n");
#endif
extern const u8 program_bin[];

#ifdef PROF
/* Writes down where the program is every now and then. */
#include <signal.h>
#include <sys/time.h>
#include <sys/ucontext.h>
#include <mach-o/dyld.h>
#include <dlfcn.h>
/* Where the loop is, which it says when it calls something. */
#define prof_pc ((u32)(X.pc & 1 ? X.pc >> 1 : (u32)((const u16 *)(H + X.pc) - P.code)))
static u64 PCS[1 << 18][10]; static u32 IPS[1 << 18], NPCS;
static void prof_tick(int s, siginfo_t *i, void *c) {
  if (NPCS >= 1 << 18) return;
  u64 *l = PCS[NPCS], fp = ((ucontext_t *)c)->uc_mcontext->__ss.__fp, sp = ((ucontext_t *)c)->uc_mcontext->__ss.__sp; IPS[NPCS++] = prof_pc;
  l[0] = ((ucontext_t *)c)->uc_mcontext->__ss.__pc;
  // Frames go up in memory; anything else is not a frame.
  for (u32 k = 1; k < 10 && fp >= sp && fp < sp + (1 << 22) && !(fp & 7); k++) { l[k] = ((u64 *)fp)[1] & 0x7FFFFFFFFFFF; u64 up = *(u64 *)fp; if (up <= fp) break; fp = up; }
}
static volatile bool prof_over;
static void prof_end(void) { prof_over = true; struct itimerval z = {0}; setitimer(ITIMER_PROF, &z, NULL); FILE *f = fopen(getenv("PROF_OUT"), "w"); for (u32 i = 0; i < NPCS; i++) { u64 sl = (u64)_dyld_get_image_vmaddr_slide(0); fprintf(f, "%llx %d", (unsigned long long)(PCS[i][0] - sl), line_at(IPS[i])); for (u32 k = 1; k < 10 && PCS[i][k]; k++) fprintf(f, " %llx", (unsigned long long)(PCS[i][k] - sl)); { Dl_info d; if (dladdr((void *)PCS[i][0], &d) && d.dli_fname && !strstr(d.dli_fname, "/apps/")) fprintf(f, " @%s", d.dli_sname ? d.dli_sname : "?"); } fputc('\n', f); } fclose(f); }
#ifdef MEMPROF
/* Who allocates: one place for each 64 KB. */
void mem_tick(u64 n) {
  static u64 rest; rest += n; u64 *f = __builtin_frame_address(0), l[10] = {0}, fp = (u64)f, sp = fp;
  for (u32 k = 0; k < 10 && fp >= sp && fp < sp + (1 << 22) && !(fp & 7); k++) { l[k] = ((u64 *)fp)[1] & 0x7FFFFFFFFFFF; u64 up = *(u64 *)fp; if (up <= fp) break; fp = up; }
  for (; rest >= 65536 && NPCS < 1 << 18; rest -= 65536) { IPS[NPCS] = prof_pc; memcpy(PCS[NPCS++], l, sizeof l); }
}
__attribute__((constructor)) static void prof_start(void) { atexit(prof_end); }
#elif PROF == 2
/* The signal comes late and at certain places more than others. Another thread that stops this one sees it anywhere. */
#include <mach/mach.h>
#include <mach/mach_time.h>
#include <pthread.h>
static u64 prof_end_of_program; // Asking for it later can wait for a lock that the stopped thread has.
static void *prof_watch(void *t) {
  thread_t th = (thread_t)(u64)t; struct mach_timebase_info b; mach_timebase_info(&b); u64 next = mach_absolute_time(), step = 200000ull * b.denom / b.numer;
  for (;;) {
    next = mach_absolute_time() + step; mach_wait_until(next); if (NPCS >= 1 << 18 || prof_over) return NULL;
    if (thread_suspend(th) != KERN_SUCCESS) return NULL;
    arm_thread_state64_t r; mach_msg_type_number_t n = ARM_THREAD_STATE64_COUNT;
    if (thread_get_state(th, ARM_THREAD_STATE64, (thread_state_t)&r, &n) == KERN_SUCCESS) {
      u64 *l = PCS[NPCS], fp = r.__fp, sp = r.__sp; IPS[NPCS++] = prof_pc; l[0] = r.__pc; u32 k = 1;
      // What the system has makes no frame of its own.
      if (l[0] > prof_end_of_program) l[k++] = r.__lr & 0x7FFFFFFFFFFF;
      for (; k < 10 && fp >= sp && fp < sp + (1 << 22) && !(fp & 7); k++) { l[k] = ((u64 *)fp)[1] & 0x7FFFFFFFFFFF; u64 up = *(u64 *)fp; if (up <= fp) break; fp = up; }
    }
    thread_resume(th);
  }
}
__attribute__((constructor)) static void prof_start(void) { prof_end_of_program = (u64)_dyld_get_image_header(0) + (1ull << 28); pthread_t t; pthread_create(&t, NULL, prof_watch, (void *)(u64)mach_thread_self()); atexit(prof_end); }
#else
__attribute__((constructor)) static void prof_start(void) { struct sigaction a = { .sa_sigaction = prof_tick, .sa_flags = SA_SIGINFO | SA_RESTART }; sigaction(SIGPROF, &a, NULL); struct itimerval t = { {0, 1000}, {0, 1000} }; setitimer(ITIMER_PROF, &t, NULL); atexit(prof_end); }
#endif
#endif
int main(void) {
  const struct Blob *b = (const void *)program_bin;
  load(b, PROGRAM_SIZE); tables();
  if (!boot(program_bin + b->at[B_IMAGE][0], b->at[B_IMAGE][1])) return 3;
  settle(); kinds();
  limits();
#ifdef LOSSES
  if (getenv("LOST_OUT")) { FILE *o = fopen(getenv("LOST_OUT"), "w"); if (o) fclose(o); }
#endif
#ifdef STRESS
#define ENV(n) (getenv(n) ? strtoull(getenv(n), NULL, 10) : 0)
  leave_at = ENV("LEAVE_AT"); leave_every = ENV("LEAVE_EVERY"); leave_break = ENV("LEAVE_BREAK"); leave_loose = ENV("LEAVE_LOOSE"); leave_crack = ENV("LEAVE_CRACK");
#endif
#ifdef __LLVM_INSTR_PROFILE_GENERATE
  // For a second training run, which goes through the copies of functions that check everything.
  if (getenv("CRACKED")) X.cracked = 1;
#endif
  program();
  if (X.unwind == 3) X.unwind = 0; // The interpreter ended the program, which is as good.
  int code = finish_up();
  if (getenv("RTSTAT")) stats();
  return code;
}
