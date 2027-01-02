/* String is in s/strings.lsr. ICU is resolved at run time on each platform. */
#include "vm.h"
#include "doors.h"
#include <dlfcn.h>

void *icu(const char *name) {
#ifdef __APPLE__
  static void *lib; if (!lib) lib = dlopen("/usr/lib/libicucore.A.dylib", RTLD_LAZY);
  void *f = lib ? dlsym(lib, name) : NULL;
#else
  // Android has a small library with some of the names, and two with all of them, which end in the version there. On Linux the files end in it as well, unless what is for developers is there, too.
  static void *lib[3]; static bool looked; void *f = NULL;
  if (!looked) {
    looked = true; lib[0] = dlopen("libicu.so", RTLD_LAZY); lib[1] = dlopen("libicuuc.so", RTLD_LAZY); lib[2] = dlopen("libicui18n.so", RTLD_LAZY);
    for (int v = 99; v >= 60 && !(lib[1] && lib[2]); v--) { char b[40]; snprintf(b, sizeof b, "libicuuc.so.%d", v); lib[1] = dlopen(b, RTLD_LAZY); snprintf(b, sizeof b, "libicui18n.so.%d", v); lib[2] = lib[1] ? dlopen(b, RTLD_LAZY) : NULL; }
  }
  for (int i = 0; i < 3 && !f; i++) if (lib[i]) f = dlsym(lib[i], name);
  for (int v = 60; v < 100 && !f; v++) { char b[80]; snprintf(b, sizeof b, "%s_%d", name, v); for (int i = 1; i < 3 && !f; i++) if (lib[i]) f = dlsym(lib[i], b); }
#endif
  if (!f) { fflush(stdout); fprintf(stderr, "no %s in the system's Unicode library\n", name); exit(3); }
  return f;
}
#define ICU(ret, name, ...) static ret (*name)(__VA_ARGS__); if (!name) name = (ret (*)(__VA_ARGS__))icu(#name)

/* Laser S cannot call the function pointers returned by dlsym. */
i32 text_compare(const u16 *a, u32 n, const u16 *b, u32 k) {
  static void *c;
  if (!c) { ICU(void *, ucol_open, const char *, int *); int e = 0; c = ucol_open("en_US", &e);
    ICU(void, ucol_setAttribute, void *, int, int, int *); ucol_setAttribute(c, 4, 17, &e); } // UCOL_NORMALIZATION_MODE on: texts that Unicode counts as the same are to compare as equal
  ICU(int, ucol_strcoll, const void *, const u16 *, i32, const u16 *, i32);
  return ucol_strcoll(c, a, n, b, k);
}

/* Existing C callers have no Cage parameter. A capture array inside the
   cage must cross as an offset, since a second overlapping loan is illegal. */
u32 str_of16(const u16 *p, u64 n) {
  u64 off = (u64)p - HEAP_AT;
  return off < HEAP_ROOM ? s_of16_at(CAGE, off, n) : s_of16(CAGE, p, n);
}
u32 cat_list(u32 l) { return s_cat_list(CAGE, l); }
i64 find(u32 s, u32 t, i64 from) { return s_find(CAGE, s, t, from); }
void expand(u32 l, u32 t, u32 s, i64 from, i64 to, u32 what, u32 n, const u64 *caps, u64 named) {
  u64 off = (u64)caps - HEAP_AT;
  if (off < HEAP_ROOM) s_expand(CAGE, l, t, s, from, to, what, n, off, NULL, 0, named);
  else s_expand(CAGE, l, t, s, from, to, what, n, 0, caps, n, named);
}

/* Fixed arities pass values in registers. Variadic doors use args_in. */
static JS(c_string) { return s_c_string(CAGE, ARG(0), n); }
DOOR(fromcharcode) DOOR(fromcodepoint) DOOR(string_raw) DOOR(concat)
#define D0(f) static JS(d_##f) { return s_##f(CAGE, self); }
#define D1(f) static JS(d_##f) { return s_##f(CAGE, self, ARG(0)); }
#define D2(f) static JS(d_##f) { return s_##f(CAGE, self, ARG(0), ARG(1)); }
D0(string) D0(valueof) D0(trim) D0(trimstart) D0(trimend) D0(upper) D0(lower) D0(locale_upper) D0(locale_lower) D0(iswell) D0(towell) D0(iterator)
D1(at) D1(charat) D1(charcodeat) D1(codepointat) D1(repeat) D1(normalize) D1(localecompare) D1(search) D1(match) D1(matchall)
D2(slice) D2(substr) D2(substring) D2(padstart) D2(padend) D2(indexof) D2(lastindexof) D2(startswith) D2(endswith) D2(includes) D2(replace) D2(replaceall)
static JS(d_split) { return s_split(CAGE, self, ARG(0), ARG(1), (u64)m); }

void init_string(void) {
  static const struct Def c = { "String", c_string, 1, D_CTOR, Q_TEXT }, st[] = { { "fromCharCode", fromcharcode, 1 }, { "fromCodePoint", fromcodepoint, 1 }, { "raw", string_raw, 1 } }, p[] = {
    { "at", d_at, 1, D_FN, Q_TEXTS }, { "charAt", d_charat, 1, D_FN, Q_TEXTS, NF_CHARAT }, { "charCodeAt", d_charcodeat, 1, D_FN, Q_TEXTS, NF_CHARCODEAT }, { "codePointAt", d_codepointat, 1, D_FN, Q_TEXTS }, { "concat", concat, 1, D_FN, Q_TEXTS }, { "endsWith", d_endswith, 1, D_FN, Q_TEXTS }, { "includes", d_includes, 1, D_FN, Q_TEXTS }, { "indexOf", d_indexof, 1, D_FN, Q_TEXTS },
    { "isWellFormed", d_iswell, 0 }, { "lastIndexOf", d_lastindexof, 1, D_FN, Q_TEXTS }, { "localeCompare", d_localecompare, 1, D_FN, Q_TEXTS }, { "match", d_match, 1 }, { "matchAll", d_matchall, 1 }, { "normalize", d_normalize, 0 }, { "padEnd", d_padend, 1, D_FN, Q_TEXTS }, { "padStart", d_padstart, 1, D_FN, Q_TEXTS },
    { "repeat", d_repeat, 1, D_FN, Q_TEXTS }, { "replace", d_replace, 2, D_FN, Q_TEXTS }, { "replaceAll", d_replaceall, 2 }, { "search", d_search, 1 }, { "slice", d_slice, 2, D_FN, Q_TEXTS }, { "split", d_split, 2, D_FN, Q_TEXTS }, { "startsWith", d_startswith, 1, D_FN, Q_TEXTS }, { "substr", d_substr, 2, D_FN, Q_TEXTS },
    { "substring", d_substring, 2, D_FN, Q_TEXTS }, { "toLocaleLowerCase", d_locale_lower, 0, D_FN, Q_TEXTS }, { "toLocaleUpperCase", d_locale_upper, 0, D_FN, Q_TEXTS }, { "toLowerCase", d_lower, 0, D_FN, Q_TEXTS }, { "toString", d_string, 0, D_FN, Q_TEXTS }, { "toUpperCase", d_upper, 0, D_FN, Q_TEXTS }, { "toWellFormed", d_towell, 0 },
    { "trim", d_trim, 0, D_FN, Q_TEXTS }, { "trimEnd", d_trimend, 0, D_FN, Q_TEXTS }, { "trimStart", d_trimstart, 0, D_FN, Q_TEXTS }, { "valueOf", d_valueof, 0, D_FN, Q_TEXTS }, { "@@iterator", d_iterator, 0 } };
  DEFS(ctor(&c, IP(I_STRING)), st); u32 o = IP(I_STRING); DEFS(o, p);
  constant(o, "trimLeft", get(REF(o), TV(trimStart)), F_HID); constant(o, "trimRight", get(REF(o), TV(trimEnd)), F_HID);
  W.i[I_FSTRINGIT] = (u32)get(REF(o), SYM(SY_ITERATOR)); W.i[I_FREPLACE] = (u32)get(REF(o), REF(word("replace"))); W.i[I_FCHARAT] = (u32)get(REF(o), REF(word("charAt")));
}
