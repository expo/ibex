/* What the compiler learns from runs: notes of a training run (-DREC), what didn't stay so (-DLOSSES), and the regular expressions of a program as C. What is written and how stands in Laser S:
   s/training.lsr, s/olds.lsr, s/losses.lsr, s/matchers.lsr and s/matchers_c.lsr. Here is what Laser S can't do itself: files, the environment, the end of the program, and the names that other C calls. */
#include "vm.h"
static FILE *NOTED;
/* Each of these hands over what is to be written. */
void ask_out(const u8 *p, u32 n) { if (fwrite(p, 1, n, NOTED) != n) perror("cannot write what was noted"); }
static __attribute__((cold, noinline)) u8 *whole_file(const char *name, size_t *n) {
  FILE *f = fopen(name, "r"); if (!f) { perror(name); exit(2); }
  u8 *all = NULL; size_t got; *n = 0; do { all = realloc(all, *n + (1 << 20)); got = fread(all + *n, 1, 1 << 20, f); *n += got; } while (got);
  fclose(f); return all;
}
/* vmrun PROGRAM --patterns LIST OUT, see main.c */
void write_patterns(const char *list, const char *to) {
  size_t n; u8 *all = whole_file(list, &n); if (!(NOTED = fopen(to, "w"))) { perror(to); exit(2); }
  s_matchers(CAGE, all, n); if (ferror(NOTED) | fclose(NOTED)) { perror(to); exit(2); }
}

#ifdef REC
static S_Training NOTES; // zeros at first, and nobody looks into it here
u64 LONG_CUT; // str_sub in rt.h counts
static void rec_out(void) { if (!(NOTED = fopen(getenv("REC_OUT"), "w"))) { perror("REC_OUT"); return; } s_rec_out(CAGE, &NOTES, LONG_CUT); if (fclose(NOTED)) perror("REC_OUT"); }
/* main.c, before the program begins. REC_WATCH is the list of places that the compiler has written beside the bytecode. However the program ends, `atexit` writes the notes. */
void rec_start(void) {
  size_t n; u8 *all = whole_file(getenv("REC_WATCH"), &n);
  if (!s_rec_start(CAGE, &NOTES, all, n)) { fprintf(stderr, "REC_WATCH: this is no list of places\n"); exit(2); }
  free(all); atexit(rec_out);
}
void rec_class(u32 c, u64 parent, u32 f) { s_rec_class(CAGE, &NOTES, c, parent, f); } // class_new in layouts_doors.c
void rec_trace(void) { s_rec_trace(CAGE, &NOTES); } // the collector
/* Instead of a function of C each expression gets the number of its row in the notes, and `rx_ran` counts there. In all other builds both are in regexp_doors.c. */
void rx_native_for(const S_Cage *m, u32 src, u32 flags, u64 *to, u32 n) { s_rec_expression(m, &NOTES, src, flags, to); }
void rx_ran(u64 row, u32 wide) { s_rec_ran(&NOTES, row, wide); }
/* ---- what the library in Laser S asks of C in every build: in all others it is empty */
#define NOTE(name, call, ...) void name(__VA_ARGS__) { call; }
#else
#define NOTE(name, call, ...) void name(__VA_ARGS__) {}
#endif
NOTE(ask_note, s_rec_value(m, &NOTES, place, base), S_Cage *m, u32 place, u32 base)
NOTE(ask_noted, s_rec_put(m, &NOTES, o, x, key, name), S_Cage *m, u64 o, u64 x, u64 key, u32 name)
NOTE(ask_noted_fun, s_rec_taken(m, &NOTES, fn, base, l, f), S_Cage *m, u32 fn, u32 base, u32 l, u64 f)
NOTE(noted_new, s_rec_made(m, &NOTES, f, newt, p), S_Cage *m, u32 f, u64 newt, u32 p)
NOTE(ask_record, s_rec_property(m, &NOTES, what == 1, r, key), S_Cage *m, u32 what, u32 r, u64 key)
NOTE(ask_record_read, s_rec_read(&NOTES, x), S_Cage *m, u64 x)
NOTE(ask_gap, s_rec_gap(&NOTES, r), const S_Cage *m, u32 r)

/* ---- a build that counts what did not stay as the notes said. vm.h says who calls these, as MISS and FORM_LOST */
#ifdef LOSSES
static S_Losses LOSSES_; // zeros at first
/* LOST_OUT is a file, to which each part of the runtime adds its lines at the end, or else they go where errors go. */
static bool lost_to(void) { NOTED = getenv("LOST_OUT") ? fopen(getenv("LOST_OUT"), "a") : stderr; return NOTED; }
static void lost_done(void) { if (NOTED != stderr) fclose(NOTED); }
static void show_forms(void) { if (lost_to()) { s_loss_forms_out(CAGE, &LOSSES_); lost_done(); } }
static void show_misses(void) { if (lost_to()) { s_loss_values_out(CAGE, &LOSSES_); lost_done(); } }
void form_lost(u32 i, bool global) { if (s_lost_form(&LOSSES_, i, global)) atexit(show_forms); }
void miss(u32 h, char what, u32 name, u64 v) { if (s_lost_value(CAGE, &LOSSES_, h, (u8)what, name, v)) atexit(show_misses); }
/* Only C can read the table that the compiler has written for clang (KINDTAGS). */
u32 ask_kind(u32 i, u8 *to, u32 room) { u32 n = (u32)strnlen(P.kindtags[i], room); memcpy(to, P.kindtags[i], n); return n; }
#endif
