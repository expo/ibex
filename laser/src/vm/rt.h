/* The part of the runtime that every compiled program carries. */
#ifdef __aarch64__
#include <arm_neon.h>
#include <arm_acle.h>
#endif
#include <math.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#ifndef __APPLE__
#include <pthread.h> // with -D_GNU_SOURCE, as runtime.lsr says it
#endif
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/time.h>
#include <sys/resource.h>
#ifdef __APPLE__
#include <malloc/malloc.h>
#else
#include <malloc.h>
#define malloc_size malloc_usable_size
#endif
typedef uint8_t u8; typedef int8_t i8; typedef uint16_t u16; typedef int16_t i16; typedef uint32_t u32; typedef int32_t i32;
#include "s_all.h"
typedef uint64_t u64; typedef int64_t i64; typedef float f32; typedef double f64;
/* The functions of Math are in s/math.lsr and say the same on every system. Here so that whoever calls C's gets those. */
#define MATH1(F) F(sin) F(cos) F(tan) F(asin) F(acos) F(atan) F(exp) F(expm1) F(log) F(log1p) F(log2) F(log10) F(cbrt) F(sinh) F(cosh) F(tanh)
#define F(n) f64 s_##n(f64) __attribute__((const));
MATH1(F) f64 s_atan2(f64, f64) __attribute__((const));
#undef F
#define sin(x) s_sin(x)
#define cos(x) s_cos(x)
#define tan(x) s_tan(x)
#define asin(x) s_asin(x)
#define acos(x) s_acos(x)
#define atan(x) s_atan(x)
#define exp(x) s_exp(x)
#define expm1(x) s_expm1(x)
#define log(x) s_log(x)
#define log1p(x) s_log1p(x)
#define log2(x) s_log2(x)
#define log10(x) s_log10(x)
#define cbrt(x) s_cbrt(x)
#define sinh(x) s_sinh(x)
#define cosh(x) s_cosh(x)
#define tanh(x) s_tanh(x)
#define atan2(y, x) s_atan2(y, x)
#ifndef __aarch64__
#include "sse.h"
#endif
#define LIKELY(x) __builtin_expect(!!(x), 1)
#define UNLIKELY(x) __builtin_expect(!!(x), 0)
#define COLD static __attribute__((cold, noinline))
/* Functions that leave most registers as they are, so that compiled code need not save its own before it has to call one. */
#define SPARES __attribute__((preserve_most, noinline))
#define FN static __attribute__((unused))
#define IN static inline __attribute__((unused))
#define ALWAYS static inline __attribute__((always_inline, unused))
/* One heap at a fixed address; everything in it is found by a 32-bit offset. */
#ifndef HEAP_AT
#define HEAP_AT 0x8000000000ull
#define HEAP_ROOM (1ull << 32)
#define STACK_AT 0xF8000000ull
/* Below the stack of values: what the loop of the interpreter needs for nearly each instruction, always at the same places.
   So it needs no register to find them, and the compiler can write into the bytecode where something is (code.rs). What
   places in the code remember, the code, the constants, the functions, the globals, and what all places remember together. */
#define CACHES_AT 0xF0000000ull
#define CODE_AT 0xF3000000ull
#define KS_AT 0xF6000000ull
#define SL_AT 0xF6E00000ull   /* views of texts, see `struct Slice` */
#define FNS_AT 0xF7000000ull
#define GLOBALS_AT 0xF7C00000ull
#define MEGA_AT 0xF7DC0000ull  /* ends at 0xF7E00000 */
#define ATC_AT 0xF7E10000ull  /* the one text of all equal ones, for those that were asked for lately */
#define FORMS_AT 0xF7E20000ull /* which form an object gets with one more property */
#endif
#define H ((u8 *)HEAP_AT)
#define TAGR 0xFFFA000000000000ull
#define TAGB 0xFFFB000000000000ull
#define UNDEFV TAGR
#define NULLV (TAGR | 1)
#ifndef FUEL
#define FUEL 1
#endif
#ifndef UNWIND
#define UNWIND 1
#endif
#ifndef GC
#define GC 1
#endif
/* Allocation goes through [top, end); hw is how far the heap has ever reached; at is where the search for room is. */
struct Run { u32 top, end; i64 fuel; u32 unwind, gc, nogc; int line; const char *what; u64 exc; u32 *sp; u64 hw, at, big, since, limit, total, runs; char *stack;
  /* For the interpreter: its stack of values, where it is, what a call gave that compiled code cannot use, whether
     compiled code can still be entered, how many globals are set, which place it was asked to go on from, and where
     the part of the heap ends that is there from the start. */
  u64 *vsp, result, self, hands; u32 pc, broken, set, site, low, back;
  /* Whether the copies of functions are of no use any more that count on every object to keep its form. */
  u32 cracked;
  /* How many objects have taken on another form while compiled code goes on, and whether a function came back because it
     waits: 1 for a value that it hands out, 2 for a promise that it waits for, 3 for what another generator answered,
     which it hands on. Whether the program has made a big integer. */
  u32 loose, yield, bigs;
  /* What policy.c looks after. Memory: the most there can be, and how much there is beside the heap. Fuel: a portion of it
     for compiled loops that create something, beside the one in `fuel`, and what is left when both are used up. What ran out, if something did. Where the stack of
     values ends. Whether built-in objects stay as they are, and the part of the heap that they are in. */
  u64 cap, side; i64 turns, spare; u64 *vs_end; u32 over, lock, from, walled; };
/* The interpreter is compiled on its own, once for all programs. It shares this with the program. */
/* It lies in the bottom of the heap, in a place that the image leaves free, so that one register leads to it and to every object. */
#define X_AT 4160u
#define X_ROOM 512u
/* At its end: where the loop of the interpreter is while C does an instruction for it, and `low` once more (s/loop.lsr). */
#define NOW_AT (X_AT + 448u)
#define TEXTS_AT (NOW_AT + 16)
/* Behind it lies `struct World` of the interpreter (vm.h). */
#define W_AT (X_AT + X_ROOM)
#define W_ROOM 1536u
_Static_assert(sizeof(struct Run) == 248 && sizeof(struct Run) <= X_ROOM, "Run in s/heap.lsr, X_ROOM in image.rs");
#define X (*(struct Run *)(HEAP_AT + X_AT))
#ifndef VM
// Behind the 4 GiB that a reference can name, and 1 MiB for the fields of the last object, the record of the heap goes on, so that an element needs no check.
// Nobody has anything there, and the system stops whoever reads or writes it.
#define HEAP_ENDS 0x100100000ull
// `Kept` is the last thing in the cage. A program compiled before a piece remembered more than it does now still has the room for it.
#define KEPT_SPARE (1u << 20)
#if defined(__ANDROID__) || defined(__ENVIRONMENT_IPHONE_OS_VERSION_MIN_REQUIRED__)
#error "a phone has no room for this heap: 43 GiB of addresses from 2^39 on. It needs places of elements in 32 bits, as before `place` in s/with.lsr was changed"
#endif
__attribute__((constructor(101))) static void cage(void) { if (mmap(CAGE, sizeof *CAGE + KEPT_SPARE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON | MAP_FIXED | MAP_NORESERVE, -1, 0) != (void *)CAGE || mprotect((u8 *)CAGE + HEAP_ENDS, sizeof(S_Heap) - HEAP_ENDS, PROT_NONE)) { perror("mmap"); _Exit(3); } }
#endif
SPARES void collect(void);
#define PORTION (1ll << 18)
#define FUEL_LEFT (X.spare + X.fuel + X.turns)
extern i64 fuel_given;
/* What the host lets the program do. It can become less at any time. */
enum { MAY_PRINT = 1, MAY_CLOCK = 2, MAY_RANDOM = 4, MAY_TIMERS = 8, MAY_OS = 16, MAY_ENV = 32, MAY_FILES = 64, MAY_NET = 128, MAY_REJECT = 256 }; // the last: go on after a rejection that nobody handles
extern volatile u32 MAY;
#define may(what) (LIKELY(MAY & (what)))
SPARES __attribute__((cold)) bool refuel(void);
/* The same with what is left, and giving what there is then, below 0 if there is none. Clang is told that this looks at
   no memory: what it does to the memory is of no concern to compiled code, which can then keep in registers what a loop
   does not change, and the fuel as well. */
__attribute__((cold, const, preserve_most, noinline)) i64 refill(i64 left);
/* The same for loops that create something. They call what does as it likes with the memory anyway. */
SPARES __attribute__((cold)) i64 more_turns(i64 left);
__attribute__((cold)) const char *over_why(void);
__attribute__((cold)) i64 fuel_for(i64 k); SPARES __attribute__((cold)) bool spare_for(i64 k); SPARES __attribute__((cold)) void give_back(void);
/* How often a typed array has lost its memory or its form. */
extern u32 MOVED;
/* What is not in the heap counts as well. */
u32 no_memory(void);
IN void *counted(void *p, u64 had) { if (UNLIKELY(!p)) no_memory(); X.side += malloc_size(p) - had; if (UNLIKELY(X.hw + X.side > X.cap)) no_memory(); return p; }
IN void *side_more(void *p, u64 n) { u64 had = p ? malloc_size(p) : 0; return counted(realloc(p, n), had); }
IN void side_free(void *p) { if (p) { X.side -= malloc_size(p); free(p); } }
#define malloc(n) counted(malloc(n), 0)
#define calloc(n, m) counted(calloc(n, m), 0)
#define realloc(p, n) side_more(p, n)
#define free(p) side_free(p)
#if GC
#define FRAME(n) u32 *fp = X.sp; for (int i = 0; i < n; i++) fp[i] = 0; X.sp = fp + n;
#define UNFRAME X.sp = fp;
/* With a type of its own, so that C knows that this changes nothing in an object: what was read from one can stay in a register. */
struct OneRoot { u32 v; };
#define ROOT(k, r) ((struct OneRoot *)fp)[k].v = (r)
#if GC == 2 /* For tests: collect at every chance, and spoil what was freed. */
#define POLL if (!X.nogc) collect();
#else
#ifdef REC
#define POLL
#else
#define POLL if (UNLIKELY(X.gc) && !X.nogc) collect();
#endif
#endif
#else
#define FRAME(n)
#define UNFRAME
#define ROOT(k, r)
#define POLL
#endif
#if FUEL
#define TICK(at) { i64 f_ = X.fuel - 1; if (UNLIKELY(f_ < 0)) f_ = refill(f_); X.fuel = f_; if (UNLIKELY(f_ < 0)) { leave(at, over_why()); goto out; } ON_TIME(at) }
#else
#define TICK(at)
#endif
#ifdef LATE /* For tests: stops if a collection is due and doesn't come while a loop goes round and round (ideas/collections-that-do-not-come.md). */
SPARES __attribute__((cold)) void late(u32 at);
#define ON_TIME(at) if (UNLIKELY(X.gc) && !X.nogc) late(at);
#else
#define ON_TIME(at)
#endif
/* Both on the way back in a loop that creates something. Such loops count on a word of their own, `turns`, and a loop that only calculates never touches it. Whoever finds that it is
   time to collect takes away what is in there (due in s/heap.lsr), and there is none until it has happened. So there is only one thing to look at, and the next turn of any such loop looks,
   whatever loops inside it have used in between. */
#if FUEL && GC == 1 && !defined(REC)
#define TICKPOLL(at) { i64 f_ = X.turns - 1; if (UNLIKELY(f_ < 0)) { f_ = more_turns(f_); X.turns = f_; if (UNLIKELY(f_ < 0)) { leave(at, over_why()); goto out; } POLL } else X.turns = f_; ON_TIME(at) }
#else
#define TICKPOLL(at) TICK(at) POLL
#endif
/* How many bytes two rows have in common, looked at 8 at a time: what is left at the end is up to the loop that asks. */
IN i64 same_row(const u8 *a, const u8 *b, i64 n) {
  for (i64 i = 0; ; i += 8) {
    if (i + 8 > n) return i;
    u64 x, y; memcpy(&x, a + i, 8); memcpy(&y, b + i, 8); if (x != y) return i + __builtin_ctzll(x ^ y) / 8;
  }
}
/* Where something in the heap is, for a loop: clang would add the start of the heap again wherever it is used. */
#define NEAR(at) ({ u8 *p_ = H + (at); __asm__("" : "+r"(p_)); p_; })
/* Fuel for many turns of a loop that are sure to come. */
#if FUEL
#define SPARE(n) (LIKELY(X.fuel > (n)) || spare_for(n))
#define SPEND(n) X.fuel -= (n);
/* What was taken for turns that did not come after all. */
#define REFUND(n) { X.fuel += (n); if (UNLIKELY(X.fuel > PORTION)) give_back(); }
#else
#define SPARE(n) true
#define SPEND(n)
#define REFUND(n)
#endif
/* The same for what takes longer the more there is, and can't end the program itself: `took` in s/heap.lsr. The next turn of whatever loop looks. */
#define FAR_AWAY __attribute__((cold, noinline, preserve_most, unused))
static FAR_AWAY void long_step(u64 n) { s_took(CAGE, n); }
#define LONG_STEP(n) LONG_WENT(n, n)
#define LONG_WENT(n, k) if (UNLIKELY((n) >= S_LONG_WAY)) { u64 went_ = (u64)(k); if (UNLIKELY(went_ >= S_LONG_WAY)) long_step(went_); } // k of n at most, for whoever stops at what it finds
#define LONG_LOOK(i, n) if (UNLIKELY((u64)(i) >= S_LONG_WAY)) LONG_STEP((i) < 0 ? (u64)(n) : (u64)(i)) // for a search among n that found place i, or -1. What is found soon has only one question to answer
/* A sum that is put together by itself. clang would add its parts to something else in an order of its own. */
#define EARLY(x) ({ i64 x_ = (x); __asm__("" : "+r"(x_)); x_; })
/* The same for many turns at once, or for fewer if there is not enough. */
#if FUEL
#define USED(k) if (UNLIKELY(k > X.fuel)) k = fuel_for(k); X.fuel -= k;
#else
#define USED(k)
#endif
#if UNWIND
#define UNWINDING UNLIKELY(X.unwind)
/* Whoever returns in the ordinary way has nothing on its way out. Clang then sees that there is nothing to ask for where a function has been put into the one that calls it. CALM_TEST asks. */
#ifdef CALM_TEST
#define CALM if (X.unwind) { fprintf(stderr, "%s returns while unwinding\n", __func__); abort(); }
#else
#define CALM __builtin_assume(!X.unwind);
#endif
#else
#define UNWINDING 0
#define CALM
#endif

#ifdef STRESS /* For tests: gives up now and then for no reason. */
static u64 leave_n, leave_at, leave_every;
#ifdef VM
extern bool leave_break, leave_loose;
#else
bool leave_break, leave_loose;
#endif
static u64 leave_crack;
FN __attribute__((noinline)) bool leave_now(void) { leave_n++; if (leave_n == leave_crack) { X.cracked = 1; return true; } return leave_n == leave_at || (leave_every && leave_n % leave_every == 0); }
#endif
#define DEEP(at) if (UNLIKELY((char *)__builtin_frame_address(0) < X.stack)) { too_deep(at); goto out; }

/* C may assume that members of different structs are different memory, so the header and the length are only ever
   read and written through this one. */
struct Hdr { u32 hdr, len; };
struct Arr { struct Hdr h; u32 cap, data; };
struct Ta { struct Hdr h; u32 data, pad; };
#define HDR(r) (((struct Hdr *)(H + (r)))->hdr)
/* A training run writes down where objects did not have the form that was expected, by function and operation, and where
   they had another one after the interpreter had done something. */
#if defined(COUNT) || defined(LOSSES)
struct Lost { u32 line, f, v, gone; u64 n; struct Lost *next; };
static struct Lost *all_lost;
static void show_lost(void) { FILE *o = getenv("LOST_OUT") ? fopen(getenv("LOST_OUT"), "a") : stderr; if (!o) return; for (struct Lost *l = all_lost; l; l = l->next) fprintf(o, "%s %llu %u %u line %u\n", l->gone == 2 ? "gap" : l->gone ? "gone" : "lost", l->n, l->f, l->v, l->line); if (o != stderr) fclose(o); }
static __attribute__((unused, noinline, cold)) void lost(struct Lost *l) { if (!l->n++) { if (!all_lost) atexit(show_lost); l->next = all_lost; all_lost = l; } }
#define OTHER_FORM(l, f, v) { static struct Lost at = { l, f, v, 0 }; lost(&at); }
#define NOT_AGAIN(l, f, v) { static struct Lost at = { l, f, v, 1 }; lost(&at); }
/* An element that is not there, where the compiler had not reckoned with that. */
#define NO_ELEM(l, f, v) { static struct Lost at = { l, f, v, 2 }; lost(&at); }
#else
#define OTHER_FORM(l, f, v)
#define NOT_AGAIN(l, f, v)
#define NO_ELEM(l, f, v)
#endif
#define LEN(r) (((struct Hdr *)(H + (r)))->len)
/* Eight bytes of anything, whatever they were written as. */
typedef u64 __attribute__((may_alias)) any64;
#define WORD(r, i) (((any64 *)(H + (r)))[i])
/* A word that may lie behind the end of an object. Whoever compares or hashes short texts reads two words without asking for the length, and doesn't use the second if it isn't theirs.
   In the heap there is always something to read. A tried build (`build --tried` of Laser S, -DTRIED here) stops who reads past an object, but not here. */
#ifdef TRIED
__attribute__((noinline, no_sanitize("address"), unused)) static u64 peek(u32 r, u32 i) { return WORD(r, i); }
#else
#define peek(r, i) WORD(r, i)
#endif
#define ARR(r) ((struct Arr *)(H + (r)))
#define TA(r) ((struct Ta *)(H + (r)))
/* Always so, which clang cannot know: it reads both here, and does not need to again in the loop that follows. */
#ifdef TRIED /* A compiled pair of 8 bytes has no `data`, and what watches the memory would stop at that. */
#define AHEAD(r)
#else
#define AHEAD(r) __builtin_assume(LEN(r) != 0xFFFFFFFFu && ARR(r)->data != 1);
#endif
#define CHARS 16u
#define EMPTY 4112u

/* Leaving compiled code: by an exception, or because an assumption did not hold. */
COLD void leave(int line, const char *what) { if (!X.unwind) { X.unwind = 2; X.line = line; X.what = what; } }
COLD void type_error(int line, const char *what) { if (!X.unwind) { X.unwind = 1; X.line = line; X.what = what; X.exc = UNDEFV; } }
#define UP8(n) (((u64)(n) + 7) & ~7ull)
/* Which 128-byte lines are in use, which objects have been marked, and the stack of roots. */
#define LINE 7
#define LINES (MK->lines)
#define MARKS (MK->marks)
#define ROOTS (CAGE->roots)
/* The stack of values has the end of the heap. So it is found by 32-bit numbers as well, and in the loop of the interpreter one register leads to all there is. */
#define VS ((u64 *)(H + STACK_AT))
#define VS_BYTES (HEAP_ROOM - STACK_AT)
/* The first collection can come later: many programs are over by then. */
#ifndef GC_FIRST
#define GC_FIRST GC_MIN
#endif
#if !defined(GC_MIN) && defined(LATE) // So that a collection falls due in many more of the tests: few of them ever take 16 MB.
#define GC_MIN (1u << 20)
#endif
#ifndef GC_MIN
#define GC_MIN (16u << 20)
#endif
#ifndef GC_MORE
#define GC_MORE 4
#endif
#ifndef GC_GROW
#define GC_GROW 2
#endif
FN void use_lines(u64 at, u64 n) { if (n) memset(LINES + (at >> LINE), 1, ((at + n - 1) >> LINE) - (at >> LINE) + 1); }
/* Room for size bytes, zeroed if `clear`: s/heap.lsr. */
COLD u32 more(u64 size, bool clear) { return s_more(CAGE, size, clear); }
ALWAYS u32 raw(u64 size) {
#if GC == 2 /* For tests: any other size would put all that comes after it askew. In a build that watches the memory s_more says so. */
  if (size & 7) { fprintf(stderr, "room for %llu bytes is asked for, and that is no multiple of 8\n", (unsigned long long)size); abort(); }
#endif
  u32 p = X.top;
  if (UNLIKELY(size > X.end - p)) return more(size, true);
  X.top = p + (u32)size;
  return p;
}
ALWAYS u32 alloc(u32 hdr, u64 size) { u32 p = raw(size); HDR(p) = hdr; return p; }
/* For a text that is written at once: what is long is not cleared first, except for what follows the last character in
   its word. `used`: how much of the size the text takes for now. */
ALWAYS u32 text_alloc(u32 hdr, u64 size, u64 used) {
  if (LIKELY(size <= 8192)) return alloc(hdr, size);
  u32 p = more(size, false); WORD(p, (used - 1) >> 3) = 0; HDR(p) = hdr; return p;
}

/* Some objects note which properties they have and in which order they got them: each has a byte with its turn. The
   number of turns so far is where other objects have their length. */
u32 in_order(u32 r, u8 *out);
void ranks_again(u32 r);
/* These bytes are never anything else, so clang knows after such a store what is in all other memory. */
struct Rank { u8 v; };
#define RANK(r, at) (((struct Rank *)(H + (r) + (at)))->v)
ALWAYS void rank_put(u32 r, u32 at) { if (!RANK(r, at)) { if (UNLIKELY(LEN(r) >= 255)) ranks_again(r); RANK(r, at) = (u8)++LEN(r); } }

/* Numbers. */
ALWAYS u64 bits(f64 x) { u64 u; memcpy(&u, &x, 8); return u; }
ALWAYS f64 dbl(u64 x) { f64 d; memcpy(&d, &x, 8); return d; }
// Not `x != x ? NAN : x`: clang (21 and 22) leaves that out behind sqrt, and undefined, which is a NaN as well, would stay undefined.
ALWAYS f64 canon(f64 x) { return x >= x ? x : (f64)NAN; }
#ifdef __ARM_FEATURE_JCVT
ALWAYS i32 toi32(f64 x) { return __jcvt(x); }
#else
COLD i32 toi32_far(f64 x) { return isfinite(x) ? (i32)(u32)(i64)fmod(x, 4294967296.0) : 0; }
ALWAYS i32 toi32(f64 x) { i64 i = vcvtd_s64_f64(x); return LIKELY(i != INT64_MAX && i != INT64_MIN) ? (i32)i : toi32_far(x); }
#endif
ALWAYS bool isnum(u64 v) { return v < TAGR; }
#ifdef __aarch64__
ALWAYS f64 js_max(f64 a, f64 b) { return vget_lane_f64(vmax_f64(vdup_n_f64(a), vdup_n_f64(b)), 0); }
ALWAYS f64 js_min(f64 a, f64 b) { return vget_lane_f64(vmin_f64(vdup_n_f64(a), vdup_n_f64(b)), 0); }
#else
ALWAYS f64 js_max(f64 a, f64 b) { return a != a || b != b ? (f64)NAN : a > b ? a : a < b ? b : dbl(bits(a) & bits(b)); } // of 0 and -0 it is 0
ALWAYS f64 js_min(f64 a, f64 b) { return a != a || b != b ? (f64)NAN : a < b ? a : a > b ? b : dbl(bits(a) | bits(b)); }
#endif
IN f64 js_round(f64 x) { f64 r = floor(x); if (x - r >= 0.5) r += 1; return copysign(r, x); }
IN f64 js_sign(f64 x) { return x > 0 ? 1 : x < 0 ? -1 : x; }
IN f64 js_pow(f64 x, f64 y) { if (y == 2.0) return x * x; if (y == 0.5 && x >= 0.0) return x == 0.0 ? 0.0 : sqrt(x); if (y == 1.0) return x; if (y == 0.0) return 1.0; if (y == -1.0) return 1.0 / x; if (y != y) return NAN; if ((x == 1 || x == -1) && isinf(y)) return NAN; return pow(x, y); }
FN f64 js_hypot(int n, const f64 *v) {
  f64 max = 0;
  bool nan = false;
  for (int i = 0; i < n; i++) { if (isinf(v[i])) return INFINITY; if (v[i] != v[i]) nan = true; f64 a = fabs(v[i]); if (a > max) max = a; }
  if (nan) return NAN;
  if (max == 0) return 0;
  f64 sum = 0, c = 0;
  for (int i = 0; i < n; i++) { f64 q = fabs(v[i]) / max, s = q * q - c, p = sum + s; c = (p - sum) - s; sum = p; }
  return sqrt(sum) * max;
}
/* To an integer, stopping at the ends of the range and giving 0 for NaN. C leaves both undefined. */
ALWAYS i64 sat(f64 x) { return vcvtd_s64_f64(x); }
/* An index from a double, or -1 if it is not one. */
COLD i64 idx_far(f64 x) { i64 i = vcvtd_s64_f64(x); return (f64)i == x ? i : -1; }
/* One instruction converts and says whether that was exact. It says no for -0 and for what does not fit 32 bits. */
ALWAYS i64 idx(f64 x) {
  if (__builtin_constant_p(x)) return x >= 0 && x <= 4294967296.0 && (f64)(i64)x == x ? (i64)x : -1;
#ifdef __ARM_FEATURE_JCVT
  i32 i; int same; __asm__("fjcvtzs %w0, %d2" : "=r"(i), "=@cceq"(same) : "w"(x));
  return LIKELY(same) ? i : idx_far(x);
#else
  i64 i = vcvtd_s64_f64(x); return LIKELY((f64)i == x) ? i : -1;
#endif
}
/* Whether a double is an integer that fits 32 bits, and not -0. */
ALWAYS bool is_i32(f64 x) { return bits((f64)(i32)vcvtd_s64_f64(x)) == bits(x); }
FN f64 mod_d(f64 a, f64 b) { if (fabs(a) <= 9007199254740992.0 && fabs(b) <= 9007199254740992.0) { i64 x = (i64)a, y = (i64)b; if ((f64)x == a && (f64)y == b && y) { i64 r = x % y; return r || !signbit(a) ? (f64)r : -0.0; } } return fmod(a, b); }
/* A place given to slice and the like, counted from the end if negative. */
IN i64 rel(f64 x, i64 len) { if (x != x) return 0; if (x <= -1) { x = ceil(x) + (f64)len; return x < 0 ? 0 : (i64)x; } return x > (f64)len ? len : (i64)x; }

/* Strings: hdr 0 has bytes, hdr 1 has 16-bit units. */
#ifndef SLICES
#define SLICES 0
#endif
#if SLICES
/* A long piece of a text can be a view of it instead of a copy. Header, length and the first 8 bytes are as in any text, so whatever only asks for those needs
   to know nothing about it. It is at least half as long as the text that it is a piece of, so it never keeps more than twice the memory of a copy. The rest is read through S8 and S16, which know a view by where it lies: all are in a place of their own. What follows it isn't zero.
   Only in programs that cut long texts again and again (main.rs). SLICES=2 is for the tests: then each piece of more than 8 characters is one. */
struct Slice { u32 hdr, len; u64 first; u32 data, of; u64 none; };
#define SL_SIZE 0x200000u
#define SL_LEAST (SLICES > 1 ? 9 : 256)
#define SLICE(r) ((struct Slice *)(H + (r)))
#define IS_SLICE(r) ((u32)(r) - (u32)SL_AT < SL_SIZE)
IN u8 *text_at(u32 r) { return H + (UNLIKELY(IS_SLICE(r)) ? SLICE(r)->data : r + 8); }
#define S8(r) text_at(r)
#define S16(r) ((u16 *)text_at(r))
/* s/sums.lsr. Both give 0 if a copy is the better way. */
IN u32 slice_new(u32 s, u32 at, u32 n, u32 w) { return s_slice_new(CAGE, s, at, n, w, SLICES > 1); }
IN u32 str_over(int n, const u32 *p) { return LIKELY(n == 2) ? s_over_two(CAGE, p[0], p[1], SLICES > 1) : s_str_over(CAGE, p, (size_t)n, SLICES > 1); }
#else
#define IS_SLICE(r) 0
#define S8(r) (H + (r) + 8)
#define S16(r) ((u16 *)(H + (r) + 8))
#endif
IN u32 unit(u32 s, i64 i) { return HDR(s) ? S16(s)[i] : S8(s)[i]; }
/* There is only one string for no text and for each character below 256, only strings with a character above 255 have
   16-bit units, and what follows the text up to the next 8 bytes is zero. So equal strings are equal word for word. */
FN u32 chr(u32 c) { if (c < 256) return CHARS + c * 16; u32 r = alloc(1, 16); LEN(r) = 1; S16(r)[0] = (u16)c; return r; }
/* Most pieces of text are short, and then this is faster than asking the system for it. */
ALWAYS void put_bytes(u8 *d, const u8 *s, u64 n) {
  typedef u64 __attribute__((may_alias, aligned(1))) w8; typedef u32 __attribute__((may_alias, aligned(1))) w4;
  if (LIKELY(n <= 16)) {
    if (n >= 8) { u64 a = *(const w8 *)s, b = *(const w8 *)(s + n - 8); *(w8 *)d = a; *(w8 *)(d + n - 8) = b; }
    else if (n >= 4) { u32 a = *(const w4 *)s, b = *(const w4 *)(s + n - 4); *(w4 *)d = a; *(w4 *)(d + n - 4) = b; }
    else if (n) { u8 a = s[0], b = s[n >> 1], c = s[n - 1]; d[0] = a; d[n >> 1] = b; d[n - 1] = c; }
  } else if (LIKELY(n <= 32)) {
    uint8x16_t a = vld1q_u8(s), b = vld1q_u8(s + n - 16); vst1q_u8(d, a); vst1q_u8(d + n - 16, b);
  } else if (LIKELY(n <= 128)) {
    u8 *de = d + n; const u8 *se = s + n;
    while (d + 32 < de) { uint8x16_t a = vld1q_u8(s), b = vld1q_u8(s + 16); vst1q_u8(d, a); vst1q_u8(d + 16, b); s += 32; d += 32; }
    uint8x16_t a = vld1q_u8(se - 32), b = vld1q_u8(se - 16); vst1q_u8(de - 32, a); vst1q_u8(de - 16, b);
  } else memcpy(d, s, n);
}
FN u32 str_new(const char *p, u32 n) { if (n < 2) return n ? chr((u8)*p) : EMPTY; u32 r = text_alloc(0, UP8(8 + (u64)n), 8 + (u64)n); LEN(r) = n; put_bytes(S8(r), (const u8 *)p, n); return r; }
/* What is left of two texts of the same length that begin with the same 8 bytes, and are longer. */
FN __attribute__((noinline)) bool str_eq_long(u32 a, u32 b) {
  u64 n = (u64)LEN(a) << HDR(a); const u8 *s = S8(a), *t = S8(b);
  if (n <= 16) { u64 x, y; memcpy(&x, s + n - 8, 8); memcpy(&y, t + n - 8, 8); return x == y; }
  if (n > 128) { LONG_STEP(n) return !memcmp(s, t, n); }
  const u8 *e = s + n - 16; uint8x16_t d = veorq_u8(vld1q_u8(e), vld1q_u8(t + n - 16));
  for (s += 8, t += 8; s < e; s += 16, t += 16) d = vorrq_u8(d, veorq_u8(vld1q_u8(s), vld1q_u8(t)));
  return !vmaxvq_u32(vreinterpretq_u32_u8(d));
}
ALWAYS bool str_eq(u32 a, u32 b) {
  if (a == b) return true;
  return WORD(a, 0) == WORD(b, 0) && peek(a, 1) == peek(b, 1) && ((LEN(a) << HDR(a)) <= 8 || str_eq_long(a, b));
}
/* Equality of heap values that may be strings. */
FN __attribute__((noinline)) bool ref_eq_more(u32 a, u32 b) { return a > 1 && b > 1 && HDR(a) < 2 && HDR(b) < 2 && str_eq(a, b); }
/* Two things that are both there from the start are different if they are not the same. */
ALWAYS bool ref_eq(u32 a, u32 b) { return a == b || ((a >= X.low || b >= X.low) && peek(a, 0) == peek(b, 0) && peek(a, 1) == peek(b, 1) && ref_eq_more(a, b)); }
/* Which of two texts comes first by their units from i to n, or 0 if those are the same. *at: how far it had to go. */
ALWAYS int cmp_units(u32 a, u32 b, u32 i, u32 n, u32 *at) {
  if (!(HDR(a) | HDR(b))) { // bytes: eight at once, the first of them highest
    const u8 *s = S8(a), *t = S8(b);
    for (; i + 8 <= n; i += 8) { u64 x, y; memcpy(&x, s + i, 8); memcpy(&y, t + i, 8); if (x != y) { *at = i; return __builtin_bswap64(x) < __builtin_bswap64(y) ? -1 : 1; } }
  }
  for (; i < n; i++) { u32 x = unit(a, i), y = unit(b, i); if (x != y) { *at = i; return x < y ? -1 : 1; } }
  return 0;
}
static FAR_AWAY int cmp_far(u32 a, u32 b, u32 n) { u32 at = n; int r = cmp_units(a, b, S_LONG_WAY, n, &at); long_step(at); return r; }
FN int str_cmp(u32 a, u32 b) {
  u32 n = LEN(a) < LEN(b) ? LEN(a) : LEN(b), at; int r = cmp_units(a, b, 0, n < S_LONG_WAY ? n : S_LONG_WAY, &at); if (r) return r; /* so much for nothing */
  if (UNLIKELY(n > S_LONG_WAY) && (r = cmp_far(a, b, n))) return r;
  return LEN(a) < LEN(b) ? -1 : LEN(a) > LEN(b);
}
/* Two or three short texts, the usual case. */
ALWAYS u32 cat_few(int n, const u32 *p, u64 len) {
  if (UNLIKELY(len > 536870888)) return no_memory();
  u32 r = text_alloc(0, UP8(8 + len), 8 + len); LEN(r) = (u32)len; u8 *to = S8(r);
  for (int i = 0; i < n; i++) { u32 m = LEN(p[i]); if (m) put_bytes(to, S8(p[i]), m); to += m; }
  return r;
}
/* Short inline copy (<= 64 bytes) with zero libc calls so leaf helpers stay frameless. */
ALWAYS void copy_short(u8 *d, const u8 *s, u32 n) {
  typedef u64 __attribute__((may_alias, aligned(1))) w8; typedef u32 __attribute__((may_alias, aligned(1))) w4;
  if (LIKELY(n <= 16)) {
    if (n >= 8) { u64 a = *(const w8 *)s, b = *(const w8 *)(s + n - 8); *(w8 *)d = a; *(w8 *)(d + n - 8) = b; }
    else if (n >= 4) { u32 a = *(const w4 *)s, b = *(const w4 *)(s + n - 4); *(w4 *)d = a; *(w4 *)(d + n - 4) = b; }
    else if (n) { u8 a = s[0], b = s[n >> 1], c = s[n - 1]; d[0] = a; d[n >> 1] = b; d[n - 1] = c; }
  } else if (n <= 32) {
    uint8x16_t a = vld1q_u8(s), b = vld1q_u8(s + n - 16); vst1q_u8(d, a); vst1q_u8(d + n - 16, b);
  } else {
    uint8x16_t a = vld1q_u8(s), b = vld1q_u8(s + 16), c = vld1q_u8(s + n - 32), e = vld1q_u8(s + n - 16);
    vst1q_u8(d, a); vst1q_u8(d + 16, b); vst1q_u8(d + n - 32, c); vst1q_u8(d + n - 16, e);
  }
}
/* Room behind texts that grow, for a few of them at once and until the next collection. */
/* `own`: the variable that alone has this text, if that is known: its cell, or for a global a number that no cell has. */
/* `big`: it is a long text. A short one never takes the place of that: copying it costs little, the long one a lot. */
#define ROOM_OF(r) CAGE->kept.sums.room[((r) >> LINE ^ (r) >> (LINE + 10)) & 1023]
/* From now on nothing goes behind this text any more. For what is no text it does no harm. */
#define SHUT(v) { S_Grow *g_ = &ROOM_OF((u32)(v)); if (UNLIKELY(g_->r == (u32)(v))) g_->r = 0; }
/* A new text, or if all but one are empty that one, and nothing goes behind it any more: whoever gets this may let it grow. */
FN u32 str_cat(int n, const u32 *p);
FN __attribute__((noinline)) u32 str_cat2_slow(u32 a, u32 b) { u32 p[2] = { a, b }; return str_cat(2, p); }
FN __attribute__((noinline)) u32 str_cat3_slow(u32 a, u32 b, u32 c) { u32 p[3] = { a, b, c }; return str_cat(3, p); }
FN __attribute__((noinline)) u32 str_cat2(u32 a, u32 b) {
  if (LIKELY(!(HDR(a) | HDR(b)))) {
    u32 la = LEN(a), lb = LEN(b); u64 len = (u64)la + lb; u64 sz = UP8(8 + len); u32 p = X.top;
    if (LIKELY(la && lb && len <= 64 && sz <= X.end - p)) {
      X.top = p + (u32)sz; HDR(p) = 0; LEN(p) = (u32)len;
      u8 *to = S8(p); copy_short(to, S8(a), la); copy_short(to + la, S8(b), lb);
      return p;
    }
  }
  return str_cat2_slow(a, b);
}
FN __attribute__((noinline)) u32 str_cat3(u32 a, u32 b, u32 c) {
  if (LIKELY(!(HDR(a) | HDR(b) | HDR(c)))) {
    u32 la = LEN(a), lb = LEN(b), lc = LEN(c); u64 len = (u64)la + lb + lc; u64 sz = UP8(8 + len); u32 p = X.top;
    if (LIKELY(len && len <= 64 && sz <= X.end - p)) {
      X.top = p + (u32)sz; HDR(p) = 0; LEN(p) = (u32)len;
      u8 *to = S8(p);
      if (la) copy_short(to, S8(a), la);
      if (lb) copy_short(to + la, S8(b), lb);
      if (lc) copy_short(to + la + lb, S8(c), lc);
      return p;
    }
  }
  return str_cat3_slow(a, b, c);
}
FN __attribute__((noinline)) u32 shut(u32 r) { SHUT(r); return r; }
FN u32 str_cat(int n, const u32 *p) {
  if (LIKELY(n == 2)) { if (UNLIKELY(!LEN(p[1]))) return shut(p[0]); if (UNLIKELY(!LEN(p[0]))) return shut(p[1]); }
#if SLICES
  if (UNLIKELY(n > 1 && LEN(p[0]) >= SL_LEAST)) { u32 r = str_over(n, p); if (LIKELY(r)) return r; }
#endif
  if (LIKELY(n == 2)) {
    if (LIKELY(!(HDR(p[0]) | HDR(p[1])) && LEN(p[0]) && LEN(p[1]))) return cat_few(2, p, (u64)LEN(p[0]) + LEN(p[1]));
  } else if (n == 3 && LIKELY(!(HDR(p[0]) | HDR(p[1]) | HDR(p[2])))) { u64 len = (u64)LEN(p[0]) + LEN(p[1]) + LEN(p[2]); if (LIKELY(len <= 64 && len)) return cat_few(3, p, len); }
  u64 len = 0; bool wide = false;
  for (int i = 0; i < n; i++) { len += LEN(p[i]); wide |= HDR(p[i]) && LEN(p[i]); }
  if (!len) return EMPTY;
  if (len > 536870888) return no_memory();
  if (len > 64) for (int i = 0; i < n; i++) if (LEN(p[i])) { if (LEN(p[i]) == len) return shut(p[i]); break; }
  u32 r = text_alloc(wide, UP8(8 + (len << wide)), 8 + (len << wide)); LEN(r) = (u32)len;
  u64 at = 0;
  for (int i = 0; i < n; i++) {
    u32 s = p[i], m = LEN(s);
    if (!wide) put_bytes(S8(r) + at, S8(s), m);
    else if (HDR(s)) memcpy(S16(r) + at, S16(s), m * 2);
    else for (u32 j = 0; j < m; j++) S16(r)[at + j] = S8(s)[j];
    at += m;
  }
  return r;
}
#ifndef GROW_MIN
#define GROW_MIN (GC == 2 ? 2 : 100)
#endif
#define ZERO8(at) *(u64 __attribute__((may_alias, aligned(1))) *)(H + (at)) = 0
/* s + t. `own`: nothing else can see s any more, so that t can go behind it. */
FN u32 str_grow(u32 s, u32 t, bool own) {
  u64 n = LEN(s), m = LEN(t); u32 w = HDR(s);
  if (!m) return s;
  S_Grow *g = &ROOM_OF(s);
  if (own && g->r == s && HDR(t) <= w && s + 8 + ((n + m) << w) + 8 <= g->end) {
    // The rest of the last word stays empty.
    u64 from = s + 8 + (n << w), to = from + (m << w); ZERO8(to);
    if (HDR(t) == w) put_bytes(S8(s) + (n << w), S8(t), m << w); else for (u64 i = 0; i < m; i++) S16(s)[n + i] = S8(t)[i];
    LEN(s) = (u32)(n + m);
    return s;
  }
  w |= HDR(t);
  if (n + m > 1u << 28) return str_cat2(s, t);
  // A short text gets a little room, so that one that is put together from single characters is not copied for each.
  u64 room = n + m < GROW_MIN ? UP8(8 + ((n + m) << w)) + 8 + ((n + m) << w >> 4 << 3) : UP8(8 + ((n + m) << w)) * 2; u32 r = text_alloc(w, room, 8 + ((n + m) << w)); LEN(r) = (u32)(n + m);
  if (HDR(s) == w) memcpy(S8(r), S8(s), n << w); else for (u64 i = 0; i < n; i++) S16(r)[i] = S8(s)[i];
  if (HDR(t) == w) put_bytes(S8(r) + (n << w), S8(t), m << w); else for (u64 i = 0; i < m; i++) S16(r)[n + i] = S8(t)[i];
  // What had no room left is not needed any more.
  if (own && g->r == s) g->r = 0;
  bool big = n + m >= GROW_MIN; g = &ROOM_OF(r); if (!CAGE->kept.sums.stopped && (big || !g->r || !g->big)) *g = (S_Grow){ r, r + (u32)room, 0, big };
  return r;
}
/* The same where most often a single character comes behind a text that has room for it. The rest of its word becomes
   empty with the same write. */
ALWAYS u32 str_adds(u32 s, u32 t) {
  u32 c = t - CHARS, n = LEN(s); S_Grow *g = &ROOM_OF(s);
  if (LIKELY(c < 4096 && g->r == s && !HDR(s) && s + 17 + (u64)n <= g->end)) { *(u64 __attribute__((may_alias, aligned(1))) *)(S8(s) + n) = c >> 4; LEN(s) = n + 1; return s; }
  return str_grow(s, t, true);
}
/* The same for several at once. */
FN u32 str_grows(u32 s, int n, const u32 *p) {
  u64 len = LEN(s); u32 w = HDR(s); bool same = true;
  for (int i = 0; i < n; i++) { len += LEN(p[i]); same &= HDR(p[i]) == w; }
  S_Grow *g = &ROOM_OF(s);
  if (same && (g->r == s ? s + 16 + (len << w) > g->end : true) && (len < GROW_MIN || len > 1u << 28)) { u32 l[25]; l[0] = s; for (int i = 0; i < n; i++) l[i + 1] = p[i]; return str_cat(n + 1, l); }
  if (!same || g->r != s || s + 16 + (len << w) > g->end) { for (int i = 0; i < n; i++) s = str_grow(s, p[i], true); return s; }
  for (int i = 0; i < n; i++) {
    u64 from = s + 8 + ((u64)LEN(s) << w), m = (u64)LEN(p[i]) << w, to = from + m; if (!m) continue;
    ZERO8(to);
    put_bytes(H + from, S8(p[i]), m); LEN(s) += LEN(p[i]);
  }
  return s;
}
/* s + t for a variable that had s when it was `len` long, and gets the sum. What came to t can have put more behind s. */
FN u32 str_sub(u32 s, i64 a, i64 b);
FN u32 str_join(u32 s, u32 len, u32 t, u32 own) {
  S_Grow *g = &ROOM_OF(s); bool mine = g->r == s && g->own == own;
  u32 w = HDR(s), had = LEN(s); u64 from = s + 8 + ((u64)had << w), to = from + ((u64)LEN(t) << w);
  if (LIKELY(mine && had == len && HDR(t) == w && to + 8 <= g->end)) { ZERO8(to); LEN(s) = had + LEN(t); put_bytes(H + from, S8(t), to - from); return s; }
  if (LEN(s) != len) { s = str_sub(s, 0, len); mine = false; }
  u32 r = str_grow(s, t, mine); g = &ROOM_OF(r);
  if (g->r == r && (mine || r != s)) g->own = own;
  return r;
}
/* Something else can see this text from now on, so it has to stay as it is. */
IN void seen_r(u32 r) { S_Grow *g = &ROOM_OF(r); if (UNLIKELY(g->r == r)) g->own = 0; }
/* The lower half of something else can look like such a text. Then that one is taken for seen, which only costs a copy. */
IN void seen_v(u64 v) { seen_r((u32)v); }
IN u32 length_of(u64 v) { return v > NULLV && v < TAGB && HDR((u32)v) < 2 ? LEN((u32)v) : 0; }
/* What a variable had, for something that does not know that it can have grown. */
FN u64 peeked(u64 v, u32 len) { if (!(v > NULLV && v < TAGB) || HDR((u32)v) > 1) return v; seen_r((u32)v); return LEN((u32)v) == len ? v : TAGR | str_sub((u32)v, 0, len); }
#ifdef REC /* How much of what texts take is long pieces that could have been views. */
extern u64 LONG_CUT;
#endif
FN u32 str_sub(u32 s, i64 a, i64 b) {
  if (a >= b) return EMPTY;
  // One that may still grow in place is not given away.
  if (a == 0 && b == LEN(s) && LIKELY(ROOM_OF(s).r != s)) return s;
  if (b - a == 1) return chr(unit(s, a));
#ifdef REC
  if (b - a >= 256 && b - a >= LEN(s) / 2) LONG_CUT += (u64)(b - a) << HDR(s);
#endif
#if SLICES
  if (!HDR(s) && b - a >= SL_LEAST) { u32 r = slice_new(s, (u32)(S8(s) - H) + (u32)a, (u32)(b - a), 0); if (LIKELY(r)) return r; }
#endif
  if (!HDR(s)) return str_new((char *)S8(s) + a, (u32)(b - a));
  // Which text had a unit that needs 16 bits lately, and where. That is looked for from the end, as texts are often cut at
  // the start again and again, and what was found is looked at before it counts.
  static struct { u32 r, at; } wide; u32 r, all = 0; i64 at = b;
  if (wide.r == s && wide.at >= a && wide.at < b && S16(s)[wide.at] > 255) all = 256, at = wide.at;
  while (all < 256 && at > a) { i64 to = at; at = at - a > 64 ? at - 64 : a; for (i64 i = at; i < to; i++) all |= S16(s)[i]; }
  if (all < 256) { r = alloc(0, UP8(8 + (b - a))); LEN(r) = (u32)(b - a); for (i64 i = a; i < b; i++) S8(r)[i - a] = (u8)S16(s)[i]; return r; }
#if SLICES
  r = b - a >= SL_LEAST ? slice_new(s, (u32)(S8(s) - H) + 2 * (u32)a, (u32)(b - a), 1) : 0; if (!r)
#endif
  { r = text_alloc(1, UP8(8 + 2 * (b - a)), 8 + 2 * (b - a)); LEN(r) = (u32)(b - a); memcpy(S16(r), S16(s) + a, 2 * (b - a)); }
  while (S16(s)[at] < 256) at++;
  wide.r = r; wide.at = (u32)(at - a);
  return r;
}
/* One character of a string as text, which can be two units. */
IN i64 point_len(u32 s, i64 i) { return HDR(s) && (S16(s)[i] & 0xFC00) == 0xD800 && i + 1 < LEN(s) && (S16(s)[i + 1] & 0xFC00) == 0xDC00 ? 2 : 1; }
IN u32 point(u32 s, i64 i) { return str_sub(s, i, i + point_len(s, i)); }
/* Compiled programs call these names directly. All longer searches than for a byte are in strings.lsr. */
static FAR_AWAY i64 find_byte_far(u32 s, u32 t, i64 at, i64 from) { const u8 *p = memchr(S8(s) + at, S8(t)[0], LEN(s) - at); i64 i = p ? p - S8(s) : -1; LONG_STEP((u64)((i < 0 ? LEN(s) : i) - from)) return i; } /* `at`: how far str_find came */
FN i64 str_find(u32 s, u32 t, i64 from) {
  if (LEN(t) == 1 && !(HDR(s) | HDR(t)) && (u64)from < LEN(s)) {
#ifdef TRIED
    return find_byte_far(s, t, from, from);
#else
    /* The first 128 bytes without a call. It reads 16 bytes at a time from where such lie, so never of a page that has nothing of the text. */
    const u8 *b = S8(s), *q = b + from, *end = b + LEN(s), *at = (const u8 *)((u64)q & ~15ull), *stop = at + 128;
    uint8x16_t c = vld1q_dup_u8(S8(t));
#ifndef __aarch64__
#define SAME_BYTES ({ u64 m_ = (u32)_mm_movemask_epi8(_mm_cmpeq_epi8(vld1q_u8(at), c)), r_ = 0; for (; m_; m_ &= m_ - 1) r_ |= 15ull << __builtin_ctzll(m_) * 4; r_; }) /* four bits for each, as on Arm */
#else
#define SAME_BYTES vget_lane_u64(vreinterpret_u64_u8(vshrn_n_u16(vreinterpretq_u16_u8(vceqq_u8(vld1q_u8(at), c)), 4)), 0) /* four bits for each */
#endif
    u64 same = SAME_BYTES & ~0ull << ((u64)q & 15) * 4;
    while (!same) { at += 16; if (at >= end) return -1; if (UNLIKELY(at == stop)) return find_byte_far(s, t, at - b, from); same = SAME_BYTES; }
    at += __builtin_ctzll(same) >> 2; return at < end ? at - b : -1;
#endif
  }
  return s_find(CAGE, s, t, from);
}
ALWAYS bool same_at(u32 s, u32 t, i64 at, i64 m) { for (i64 i = 0; i < m; i++) if (unit(s, at + i) != unit(t, i)) return false; return true; }
static FAR_AWAY bool same_at_long(u32 s, u32 t, i64 at, i64 m) { LONG_STEP(m) return same_at(s, t, at, m); }
FN bool str_at(u32 s, u32 t, i64 at) { i64 m = LEN(t); if (at < 0 || at + m > LEN(s)) return false; return UNLIKELY(m >= S_LONG_WAY) ? same_at_long(s, t, at, m) : same_at(s, t, at, m); }
FN u32 str_case(u32 s, bool up) { return s_cased(CAGE, s, up); }
IN bool is_space(u32 c) { return c == 32 || (c >= 9 && c <= 13) || c == 0xA0 || c == 0xFEFF || c == 0x2028 || c == 0x2029 || c == 0x1680 || (c >= 0x2000 && c <= 0x200A) || c == 0x202F || c == 0x205F || c == 0x3000; }
FN u32 str_trim(u32 s) { i64 a = 0, b = LEN(s); while (a < b && is_space(unit(s, a))) a++; while (b > a && is_space(unit(s, b - 1))) b--; LONG_WENT(LEN(s), LEN(s) - (b - a)) return str_sub(s, a, b); }
FN u32 str_repeat(u32 s, i64 n) {
  if (n <= 0 || !LEN(s)) return EMPTY;
  if (n > 536870888 || n * LEN(s) > 536870888) return no_memory();
  return n == 1 ? s : s_padded(CAGE, EMPTY, n * LEN(s), s, false);
}
FN u32 str_pad(u32 s, i64 n, u32 pad, bool start) {
  if (n <= LEN(s) || !LEN(pad)) return s;
  if (n > 536870888) return no_memory();
  return s_padded(CAGE, s, n, pad, start);
}
/* The shortest decimal that reads back as the same number, written the way JavaScript does. */
IN int int_text(i64 x, char *out) {
  char b[24], *e = b + 24, *p = e; u64 u = x < 0 ? -(u64)x : (u64)x;
  do *--p = (char)('0' + u % 10); while (u /= 10);
  if (x < 0) *--p = '-';
  memcpy(out, p, (size_t)(e - p)); out[e - p] = 0; return (int)(e - p);
}
/* The shortest decimal that reads back as the same number, written the way JavaScript does: s/digits.lsr. */
ALWAYS int num_text(f64 x, char *out) { int n = (int)s_num_text(x, (u8 *)out); out[n] = 0; return n; }
FN u32 num_str(f64 x) { if (x >= 0 && x < 10 && x == (int)x) return chr('0' + (u32)x); char b[64]; int n = num_text(x, b); return str_new(b, (u32)n); }
FN u32 bool_str(bool b) { return b ? str_new("true", 4) : str_new("false", 5); }
FN u32 radix_str(f64 x, i64 radix) {
  if (radix == 10) return num_str(x);
  if (x != trunc(x) || fabs(x) >= 9007199254740992.0) return s_in_radix(CAGE, x, (u32)radix);
  char b[80]; int i = 80; u64 n = (u64)fabs(x);
  do { b[--i] = "0123456789abcdefghijklmnopqrstuvwxyz"[n % radix]; n /= radix; } while (n);
  if (x < 0) b[--i] = '-';
  return str_new(b + i, 80 - i);
}
/* toFixed: s/digits.lsr for small numbers, s/numbers.lsr for large numbers or > 19 digits. */
FN u32 fixed_str(f64 x, i64 digits) {
  if (x != x || fabs(x) >= 1e21) return num_str(x);
  char b[160]; int n = (int)s_fixed_text(x, (u32)digits, (u8 *)b); if (LIKELY(n)) return str_new(b, (u32)n);
  return str_new(b, s_fixed_long(x, (u32)digits, (u8 *)b));
}
f64 str_num(u32 s);
/* Values of any kind. */
IN bool is_str(u32 r) { return r > 1 && HDR(r) < 2; }
/* How many units of a text from `at` on and before `end` are below 128 in a row. They are put into the bytes at `to` from
   the place `pos` on, if there are any, as far as there is room. */
FN i64 ascii_run(u32 s, i64 at, i64 end, u32 to, i64 pos, i64 room) {
  if (end > (i64)LEN(s)) end = LEN(s);
  if (at < 0 || pos < 0 || at >= end) return 0;
  i64 n = end - at, i = 0; u8 *out = H + to + pos;
  if (to && n > room - pos) n = room - pos;
  if (!HDR(s)) {
    const u8 *p = S8(s) + at;
    for (; i + 16 <= n; i += 16) { uint8x16_t x = vld1q_u8(p + i); if (vmaxvq_u8(x) >= 128) break; if (to) vst1q_u8(out + i, x); }
    if (i + 8 <= n) { u64 x; memcpy(&x, p + i, 8); if (!(x & 0x8080808080808080ull)) { if (to) memcpy(out + i, &x, 8); i += 8; } }
    if (i + 4 <= n) { u32 x; memcpy(&x, p + i, 4); if (!(x & 0x80808080u)) { if (to) memcpy(out + i, &x, 4); i += 4; } }
    for (; i < n && p[i] < 128; i++) if (to) out[i] = p[i];
  } else {
    const u16 *p = S16(s) + at;
    for (; i + 8 <= n; i += 8) { uint16x8_t x = vld1q_u16(p + i); if (vmaxvq_u16(x) >= 128) break; if (to) vst1_u8(out + i, vmovn_u16(x)); }
    for (; i < n && p[i] < 128; i++) if (to) out[i] = (u8)p[i];
  }
  return i < 0 ? 0 : i;
}
FN f64 num_v(u64 v) { if (isnum(v)) return dbl(v); u32 r = (u32)v; if (v >= TAGB) return r; if (r == 0) return NAN; if (r == 1) return 0; return is_str(r) ? str_num(r) : NAN; }
IN bool is_obj(u64 v) { return v >= TAGR && v < TAGB && (u32)v > 1 && HDR((u32)v) > 1; }
IN bool true_r(u32 r) { return r > 1 && (HDR(r) > 1 || LEN(r)); }
IN bool true_d(f64 x) { return x == x && x != 0; }
FN bool true_v(u64 v) { return isnum(v) ? true_d(dbl(v)) : v >= TAGB ? (u32)v : true_r((u32)v); }
FN bool eq_vv(u64 a, u64 b) { if (isnum(a) && isnum(b)) return dbl(a) == dbl(b); if (a == b) return !isnum(a); return a >= TAGR && a < TAGB && b >= TAGR && b < TAGB && ref_eq((u32)a, (u32)b); }
FN bool loose_vv(u64 a, u64 b) { if (eq_vv(a, b)) return true; bool na = (a | 1) == NULLV, nb = (b | 1) == NULLV; if (na || nb) return na && nb; if (is_str((u32)a) && a >= TAGR && a < TAGB && is_str((u32)b) && b >= TAGR && b < TAGB) return false; return num_v(a) == num_v(b); }
FN u32 str_v(u64 v) { if (isnum(v)) return num_str(dbl(v)); u32 r = (u32)v; if (v >= TAGB) return bool_str(r); return r == 0 ? str_new("undefined", 9) : r == 1 ? str_new("null", 4) : r; }
FN u64 add_v(u64 a, u64 b) { if ((!isnum(a) && a < TAGB && (u32)a > 1) || (!isnum(b) && b < TAGB && (u32)b > 1)) { u32 p[2] = { str_v(a), str_v(b) }; return TAGR | str_cat(2, p); } return bits(canon(num_v(a) + num_v(b))); }
/* Less than, for values that may be strings: 1 yes, 0 no, -1 not comparable. */
FN int less_v(u64 a, u64 b) { if (!isnum(a) && !isnum(b) && a < TAGB && b < TAGB && is_str((u32)a) && is_str((u32)b)) return str_cmp((u32)a, (u32)b) < 0; f64 x = num_v(a), y = num_v(b); return x != x || y != y ? -1 : x < y; }

/* Arrays and typed arrays. Elements of different types are told apart so that Clang knows they do not overlap. */
#define ELEMS(T, S) ELEMS_(T, S, )
#define ELEMS_(T, S, how) struct how E_##S { T v; }; \
  ALWAYS T get_##S(u32 data, i64 i) { return ((struct E_##S *)(H + data))[i].v; } \
  ALWAYS T get_near_##S(const u8 *data, i64 i) { return ((const struct E_##S *)data)[i].v; } \
  ALWAYS void set_near_##S(u8 *data, i64 i, T x) { ((struct E_##S *)data)[i].v = x; } \
  ALWAYS void set_##S(u32 data, i64 i, T x) { ((struct E_##S *)(H + data))[i].v = x; }
/* Up to so many elements are sorted in place, and copied to the stack for that if the program does the comparing. */
#define FEW 16
#define ARRAYS(T, S) ARRAYS_(T, S, )
#define ARRAYS_(T, S, how) ELEMS_(T, S, how) \
  ALWAYS void push_##S(u32 a, T x) { u32 n = LEN(a); if (UNLIKELY(n == ARR(a)->cap)) grow(a, (u64)n + 1, sizeof(T)); set_##S(ARR(a)->data, n, x); LEN(a) = n + 1; } \
  ALWAYS void fill_##S(u32 data, i64 from, i64 to, T x) { for (i64 i = from; i < to; i++) set_##S(data, i, x); LONG_STEP(to - from) } \
  ALWAYS void sort_##S(T *a, i64 n, bool (*gt)(u32, T, T), u32 ctx) { \
    if (n < 2) return; \
    if (n <= FEW) { for (i64 i = 1; i < n; i++) { T x = a[i]; i64 j = i; for (; j > 0; j--) { T y = a[j - 1]; if (!gt(ctx, y, x)) break; a[j] = y; } a[j] = x; } return; } LONG_STEP(n * 32) \
    T *b = malloc(n * sizeof(T)), *from = a, *to = b; \
    for (i64 lo = 0; lo < n; lo += 8) { i64 hi = lo + 8 < n ? lo + 8 : n; for (i64 i = lo + 1; i < hi; i++) { T x = a[i]; i64 j = i; for (; j > lo && gt(ctx, a[j - 1], x); j--) a[j] = a[j - 1]; a[j] = x; } } \
    for (i64 w = 8; w < n; w *= 2) { \
      for (i64 lo = 0; lo < n; lo += 2 * w) { \
        i64 m = lo + w < n ? lo + w : n, hi = lo + 2 * w < n ? lo + 2 * w : n, i = lo, j = m, k = lo; \
        if (j < hi && !gt(ctx, from[j - 1], from[j])) { memcpy(to + lo, from + lo, (hi - lo) * sizeof(T)); continue; } \
        while (i < m && j < hi) { if (gt(ctx, from[i], from[j])) to[k++] = from[j++]; else to[k++] = from[i++]; } \
        while (i < m) to[k++] = from[i++]; \
        while (j < hi) to[k++] = from[j++]; \
      } \
      T *t = from; from = to; to = t; \
    } \
    if (from != a) memcpy(a, from, n * sizeof(T)); \
    free(b); \
  }
COLD void grow(u32 a, u64 need, u32 size) {
  u64 cap = ARR(a)->cap * 2ull;
  if (cap < need) cap = need;
  if (cap < 4) cap = 4;
  if (cap * size > 0xF0000000ull) { no_memory(); return; }
  u64 bytes = UP8(cap * size), had = UP8((u64)ARR(a)->cap * size);
  if (had && X.top == ARR(a)->data + (u32)had && bytes - had <= X.end - X.top) { X.top += (u32)(bytes - had); ARR(a)->cap = (u32)cap; return; }
  u32 p = raw(bytes);
  memcpy(H + p, H + ARR(a)->data, (u64)LEN(a) * size);
  ARR(a)->data = p; ARR(a)->cap = (u32)cap;
}
/* How many bytes are the same in a row: those of one array from `i` on, and of another one from `j` on. At most n. */
FN i64 same_bytes(u32 a, i64 i, u32 b, i64 j, i64 n) {
  if (i < 0 || j < 0) return 0;
  if (n > (i64)LEN(a) - i) n = (i64)LEN(a) - i;
  if (n > (i64)LEN(b) - j) n = (i64)LEN(b) - j;
  if (n <= 0) return 0;
  const u8 *p = H + TA(a)->data + i, *q = H + TA(b)->data + j; i64 k = 0; u64 x, y;
  for (; k + 8 <= n; k += 8) { memcpy(&x, p + k, 8); memcpy(&y, q + k, 8); if (x != y) return k + (__builtin_ctzll(x ^ y) >> 3); }
  if (n >= 8 && k < n) { memcpy(&x, p + n - 8, 8); memcpy(&y, q + n - 8, 8); return x == y ? n : n - 8 + (__builtin_ctzll(x ^ y) >> 3); }
  while (k < n && p[k] == q[k]) k++;
  return k;
}
/* How many bytes of an array from `at` on and before `end` are below 128 in a row. They are put at the end of an array of
   whole numbers, as long as it has less than `most` elements then. */
FN i64 ascii_units(u32 s, i64 at, i64 end, u32 to, i64 most) {
  u32 had = LEN(to); if (end > (i64)LEN(s)) end = LEN(s);
  i64 n = end - at, i = 0; if (n > most - 1 - had) n = most - 1 - had;
  if (at < 0 || n <= 0) return 0;
  if (had + (u64)n + 8 > ARR(to)->cap) { grow(to, had + (u64)n + 8, 4); if (had + (u64)n + 8 > ARR(to)->cap) return 0; }
  const u8 *p = H + TA(s)->data + at; u32 *out = (u32 *)(H + ARR(to)->data) + had; i64 all = (i64)LEN(s) - at;
  while (i < n) {
    if (i + 8 > all) { if (p[i] >= 128) break; out[i] = p[i]; i++; continue; }
    u64 x; memcpy(&x, p + i, 8); u64 high = x & 0x8080808080808080ull;
    uint16x8_t w = vmovl_u8(vcreate_u8(x)); vst1q_u32(out + i, vmovl_u16(vget_low_u16(w))); vst1q_u32(out + i + 4, vmovl_u16(vget_high_u16(w)));
    if (high) { i += __builtin_ctzll(high) >> 3; break; }
    i += 8;
  }
  if (i > n) i = n;
  LEN(to) = had + (u32)i; return i;
}
/* An array with room for cap elements right behind it. */
ALWAYS u32 arr_new(u32 hdr, u64 len, u64 cap, u32 size) {
  if (UNLIKELY(cap * size > 0xF0000000ull)) return no_memory();
  u32 a = alloc(hdr, 16 + UP8(cap * size));
  LEN(a) = (u32)len; ARR(a)->cap = (u32)cap; ARR(a)->data = a + 16;
  return a;
}
/* Makes the array longer, leaving a gap of n at i, or drops n from i on. */
FN void arr_open(u32 a, i64 i, i64 n, u32 size) { u64 len = LEN(a); if (len + n > ARR(a)->cap) grow(a, len + n, size); LONG_STEP(len - i) u8 *d = H + ARR(a)->data; memmove(d + (i + n) * size, d + i * size, (len - i) * size); LEN(a) = (u32)(len + n); }
/* From the start of a long array: what is left stays where it is, so that a queue does not have to be moved for each
   thing that is taken out of it. The room in front is found again when the array grows or is collected. */
FN void arr_cut(u32 a, i64 i, i64 n, u32 size) {
  u64 len = LEN(a);
  if (!i && len - n > 32 && !((u64)n * size & 7)) { ARR(a)->data += (u32)n * size; ARR(a)->cap -= (u32)n; LEN(a) = (u32)(len - n); return; }
  LONG_STEP(len - i - n) u8 *d = H + ARR(a)->data; memmove(d + i * size, d + (i + n) * size, (len - i - n) * size); LEN(a) = (u32)(len - n);
}
/* An array for someone who may change it, in place of one in the image. */
#define rest_own(v, size) (TAGR | (u64)own_(ref_of(v), size))
FN u32 arr_copy(u32 hdr, u32 a, i64 from, i64 to, u32 size) { if (to < from) to = from; u32 r = arr_new(hdr, to - from, to - from, size); memcpy(H + ARR(r)->data, H + ARR(a)->data + from * size, (to - from) * size); return r; }
FN u32 own_(u32 a, u32 size) { return a >= 2 && a < X.low ? arr_copy(HDR(a), a, 0, LEN(a), size) : a; }
ARRAYS(i32, i32) ARRAYS(u32, u32) ARRAYS(i64, i64) ARRAYS(f64, f64) ARRAYS(bool, b) ARRAYS(u32, r) ARRAYS(u64, v) ARRAYS(i32, h) ARRAYS(u32, g)
/* Stands for an element that is not there in an array of integers. */
#define NO_INT (-2147483647 - 1)
/* An integer that can be missing, as a value, as a number, and back. */
#define none_v(e, none) ({ i64 n_ = (e); n_ == NO_INT ? (none) : bits((f64)(i32)n_); })
#define none_d(e) dbl(none_v(e, UNDEFV))
#define none_0(e) ({ i64 n_ = (e); n_ == NO_INT ? 0 : n_; })
#define v_none(v) ({ u64 v_ = (v); isnum(v_) ? (i64)dbl(v_) : NO_INT; })
/* Several of them can look at the same memory, each in its own way. */
#define ANYHOW __attribute__((may_alias))
ELEMS_(i8, ta0, ANYHOW) ELEMS_(u8, ta1, ANYHOW) ELEMS_(u8, ta2, ANYHOW) ELEMS_(i16, ta3, ANYHOW) ELEMS_(u16, ta4, ANYHOW) ARRAYS_(i32, ta5, ANYHOW) ARRAYS_(u32, ta6, ANYHOW) ELEMS_(f32, ta7, ANYHOW) ARRAYS_(f64, ta8, ANYHOW)
ALWAYS u8 clamp8(f64 x) { return x != x || x <= 0 ? 0 : x >= 255 ? 255 : (u8)nearbyint(x); }
IN u32 ta_new(u32 hdr, u64 len, u32 size) { if (UNLIKELY(len * size > 0xF0000000ull)) return no_memory(); u32 a = alloc(hdr, 16 + UP8(len * size)); LEN(a) = (u32)len; TA(a)->data = a + 16; return a; }
void more_views(u32 b);
IN u32 ta_sub(u32 a, i64 from, i64 to, u32 size) { u32 r = alloc(HDR(a), 16); LEN(r) = to > from ? (u32)(to - from) : 0; TA(r)->data = TA(a)->data + (u32)(from * size); TA(r)->pad = a; if (UNLIKELY(TA(a)->pad)) more_views(TA(r)->pad = TA(a)->pad); return r; }

/* Generated json() owns the traversal and tests this sentinel to fall back on deep inputs. */
#define DEEP_END 500
/* Console and I/O take ownership of p and call free. Keep allocation and the inline
   literal append here so generated code can fold constant lengths and stores. */
typedef struct { char *p; u64 n, cap; u32 deep; } Sb;
static Sb SPARE; // The memory of the last text, for the next one.
/* On a large growth generated JSON restarts in S for the limit in UTF-16
   units. Stay below half the limit since the new capacity doubles. The
   generated caller still writes its literal or number before checking deep. */
#define SB_RETRY (0x1fffffe8u / 2)
FN void sb_room(Sb *s, u64 n) {
  if (s->deep && s->n + n > SB_RETRY) {
    s->deep = DEEP_END; s->n = 0;
    if (n <= s->cap) return;
  }
  if (!s->p && SPARE.p) { s->p = SPARE.p; s->cap = SPARE.cap; SPARE.p = NULL; if (n <= s->cap) return; }
  s->cap = s->n + n < 128 ? 256 : (s->n + n) * 2; s->p = realloc(s->p, s->cap);
  if (UNLIKELY(!s->p)) no_memory();
}
FN void sb_free(Sb *s) { if (!SPARE.p && s->cap < 4 << 20) SPARE = *s; else free(s->p); s->p = NULL; }
IN void sb_put(Sb *s, const char *p, u64 n) { if (UNLIKELY(s->n + n > s->cap)) sb_room(s, n); memcpy(s->p + s->n, p, n); s->n += n; }
/* Lend the writer the unused bytes of the C buffer, including room for any double. */
IN void sb_num(Sb *s, f64 x) {
  if (UNLIKELY(s->cap - s->n < 64)) sb_room(s, 64);
  s->n += s_json_number(x, (u8 *)s->p + s->n);
}
/* Only C may resize p. The S writer returns the next unit above the byte count
   when an escape or a multibyte sequence would run out of space. */
FN void sb_utf8(Sb *s, u32 r, bool quote) {
  if (!quote && !LEN(r)) return;
  u32 from = 0;
  do {
    u64 need = (u64)LEN(r) - from + 9;
    if (UNLIKELY(s->cap - s->n < need)) {
      if (quote && s->n + need > SB_RETRY) { s->deep = DEEP_END; return; }
      sb_room(s, need);
    }
    u64 room = s->cap - s->n;
    u64 wrote = s_put_utf8(CAGE, r, from, quote, (u8 *)s->p + s->n, room > INT32_MAX ? INT32_MAX : room);
    s->n += (u32)wrote;
    from = (u32)(wrote >> 32);
  } while (from);
}
/* Release the allocation here, after S has consumed the loan. A larger buffer
   exceeds the S slice limit and cannot encode a JS string of at most 536870888 units. */
FN u32 sb_str(Sb *s) {
  if (UNLIKELY(s->n > INT32_MAX)) return no_memory();
  u32 r = s->n ? s_finish_utf8(CAGE, (const u8 *)s->p, s->n) : EMPTY;
  sb_free(s);
  return r;
}
void print_str(FILE *f, u32 r); // Leads to s_print_text in s/console.lsr.
FN f64 now_ms(void) { struct timeval t; gettimeofday(&t, NULL); return (f64)t.tv_sec * 1000 + t.tv_usec / 1000; }
f64 perf_now(void);                                         // in milliseconds since the start, by a clock that nobody sets
static u32 link_of(u32 map);
IN u32 ref_of(u64 v) { return v >= TAGR && v < TAGB ? (u32)v : 0; }
IN bool marked(u32 r) { return r < X.low || MARKS[r >> 9] >> (r >> 3 & 63) & 1; }
IN void mark(u32 r) {
  if (r < MK->low) return;
  u64 *w = &MARKS[r >> 9], bit = 1ull << (r >> 3 & 63);
  if (*w & bit) return;
  *w |= bit; MK->work[MK->n++] = r;
}
/* Marks a root, which can also be the entries inside a Map. Those may have moved on to a store that nothing else knows. */
IN void mark_root(u32 r) { if (r & 2) { mark(r - 2); mark(link_of(r - 2)); } else mark(r); }
#ifndef VM
/* The collector is in s/heap.lsr. The program supplies the size of each of its own kinds of object, 0 if it is none of them, and
   the references in it. */
static u64 size_of(u32 r);
static void trace(u32 r);
static void mark_globals(void);
uint64_t own_trace(const S_Heap *heap, S_Marks *gc, uint32_t r) { u64 n = size_of(r); if (n) trace(r); return n; }
void mark_rest(S_Cage *m) { mark_globals(); }
/* Puts what the program starts with in the heap. */
static bool boot(const void *image, u32 size) {
  memcpy(H, image, X_AT); memcpy(H + W_AT + W_ROOM, (const u8 *)image + W_AT + W_ROOM, size - W_AT - W_ROOM);
  X.low = MK->low = size;
  X.hw = ((u64)size + 127) >> LINE << LINE; X.fuel = INT64_MAX; X.sp = ROOTS; X.vsp = VS; X.limit = GC_FIRST; X.at = X.big = X.hw >> LINE;
  use_lines(0, size);
#ifdef __APPLE__
  struct rlimit l; getrlimit(RLIMIT_STACK, &l);
  X.stack = (char *)__builtin_frame_address(0) - (l.rlim_cur > 1u << 30 ? 1u << 30 : l.rlim_cur) + (256u << 10);
#else
  // Here the limit counts what the program was called with as well, which can be megabytes, and lies above us. So whoever knows where the stack ends is asked.
  pthread_attr_t a; void *low = NULL; size_t n = 0; char *most = (char *)__builtin_frame_address(0) - (1u << 30);
  if (pthread_getattr_np(pthread_self(), &a) || pthread_attr_getstack(&a, &low, &n)) { perror("stack"); _Exit(3); }
  X.stack = ((char *)low > most ? (char *)low : most) + (256u << 10);
#endif
  return true;
}
static void stats(void) {
  struct rusage u; getrusage(RUSAGE_SELF, &u);
#ifdef CLEARTIME
  { extern u64 clear_t, clear_n; fprintf(stderr, "cleared %.1f MB in %.2f ms\n", clear_n / 1e6, clear_t / 24e3); }
#endif
  fprintf(stderr, "allocated %.1f MB, heap %.1f MB, peak %.1f MB, %llu collections, %llu hand-overs%s%s, fuel used %lld\n", (X.total + X.since) / 1e6, X.hw / 1e6, (f64)u.ru_maxrss / 1e6, (unsigned long long)X.runs, (unsigned long long)X.hands, X.broken ? " and then the interpreter alone" : "", X.cracked ? ({ static char c[60]; snprintf(c, sizeof c, ", copies that check everything after %s %u", X.cracked >> 31 ? "global" : "kind", X.cracked << 1 >> 1); c; }) : "", (long long)(fuel_given - FUEL_LEFT));
}
#endif
