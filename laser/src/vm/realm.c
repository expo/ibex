/* What C has to say when a program starts: which functions of its own the library consists of, and where the program lies, outside of the cage. How the built-in objects are made of it is s/realm.lsr. */
#include "vm.h"

static JS(nothing) { return UNDEFV; }
static JS(thrower) { THROW_TYPE("'caller', 'callee', and 'arguments' properties may not be accessed on strict mode functions or the arguments objects for calls to them"); }
extern const struct Def BOTH_NEXT;
/* Each part has its tables of functions beside those functions, and calls DEFS and ctor with them. The order is the one of the names in the global object. */
__attribute__((visibility("hidden"))) void library(S_Cage *m) {
  init_object(); init_function(); init_error(); init_iter(); init_array(); init_string(); init_number(); init_big(); init_map(); init_json(); init_regexp(); init_date(); init_promise(); init_typed(); init_proxy(); init_console();
}
__attribute__((cold)) void realm(void) {
  static const struct Def none = { "", nothing, 0 }, refuses = { "", thrower, 0 };
  s_realm(CAGE, KNOWN_, P.lexical, P.nglob, P.shared, P.nshared, P.ntemplates, P.ncache, (u64)&none, (u64)&refuses, (u64)&BOTH_NEXT);
}
/* What each header stands for. This comes before anything is made. The kinds of a compiled program and what compiled code has of its own about them lie outside of the cage. */
void kinds(void) {
  _Static_assert(sizeof *KT == sizeof *CAGE->kinds, "cage.lsr"); if (HEADS > sizeof CAGE->kinds / sizeof *KT) { fprintf(stderr, "the program is too large\n"); exit(3); }
  KT = (struct Kind *)CAGE->kinds; X.side += HEADS * sizeof *KT; TYPEOF = calloc(HEADS, sizeof *TYPEOF);
  s_kinds(CAGE); if (P.nkinds) memcpy(KT + KIND0, P.kinds, P.nkinds * sizeof *KT);
  tables_in();
  u32 n = P.nheads ? P.nheads : KIND0 + 4 * P.nkinds + 1; if (!DICTS) DICTS = calloc(n, 1);
  s_kinds_of_program(CAGE, P.nkinds, DICTS, n);
}
/* Puts the program where the loop of the interpreter looks for it: CACHES_AT and so on in rt.h. */
static void *settled(u64 at, u64 end, const void *from, u64 size) {
  if (size > end - at) { fprintf(stderr, "the program is too large\n"); exit(3); }
  if (from) memcpy(H + at, from, size);
  return H + at;
}
void settle(void) {
  P.code = settled(CODE_AT, KS_AT, P.code, P.ncode * 2ull); P.ks = settled(KS_AT, SL_AT, P.ks, P.nks * 8ull); settled(FNS_AT, GLOBALS_AT, NULL, P.nfns * (sizeof *P.fns + sizeof(struct Root))); P.fns = settled(FNS_AT, GLOBALS_AT, P.fns, P.nfns * sizeof *P.fns);
  if (P.nloops) settled(CODE_AT, KS_AT, NULL, P.ncode * 4ull + (S_CODE_END - S_LOOP_AT)); // behind the code: `note_loops` in s/resume.lsr
  W.cache = settled(CACHES_AT, S_SLOTS_AT, NULL, (P.ncache + 1ull) * sizeof *W.cache); W.gv = settled(GLOBALS_AT, MEGA_AT, NULL, (P.nglob + 1ull) * 8); W.mega = settled(MEGA_AT, ATC_AT, NULL, 8192 * 32);
  for (u16 i = 0; i < 4; i++) W.in_order[i] = i;
  W.first = NONE; // in a compiled program there are none of the interpreter's own forms, and s/calls.lsr, json.lsr and loop.lsr ask here. For all others `layouts` says it
}
bool load(const void *blob, u64 size) {
  const struct Blob *b = blob; const u8 *p = blob; X.cap = CACHES_AT; X.vs_end = VS + VS_BYTES / 8 - 65536;
  if (size < sizeof *b || b->magic != BLOB_MAGIC) return false;
#define PART(i) (const void *)(p + b->at[i][0])
  P.code = PART(B_CODE); P.ks = PART(B_KS); P.lines = PART(B_LINES); P.fns = PART(B_FNS); P.classes = PART(B_CLASSES); P.methods = PART(B_METHODS); P.handlers = PART(B_HANDLERS); P.templates = PART(B_TEMPLATES); P.strings = PART(B_STRINGS); P.gnames = PART(B_GNAMES); P.lexical = PART(B_LEXICAL); P.policy = PART(B_POLICY); P.enums = PART(B_ENUMS);
  P.ncode = b->at[B_CODE][1]; P.nks = b->at[B_KS][1]; P.nlines = b->at[B_LINES][1]; P.nfns = b->at[B_FNS][1]; P.nclass = b->at[B_CLASSES][1]; P.nhandlers = b->at[B_HANDLERS][1]; P.ntemplates = b->at[B_TEMPLATES][1]; P.nstrings = b->at[B_STRINGS][1]; P.nglob = b->at[B_GNAMES][1];
  P.ncache = b->caches; P.low = b->at[B_IMAGE][1]; P.nenums = b->at[B_ENUMS][1];
  return true;
}
