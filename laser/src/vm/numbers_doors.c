/* Doors and tables for Number, Boolean, Math and BigInt (implemented in s/numbers.lsr and s/big.lsr). */
#include "vm.h"
#include "doors.h"

/* Fixed-arity doors pass arguments directly in registers, avoiding args_in() heap copying for 0/1/2-arg functions. */
#define D0(name) static JS(name) { return s_##name(CAGE); }
#define DS0(name) static JS(name) { return s_##name(CAGE, self); }
#define DS1(name) static JS(name) { return s_##name(CAGE, self, ARG(0)); }
#define DS1N(name) static JS(name) { return s_##name(CAGE, self, ARG(0), n); }
#define D1(name) static JS(name) { return s_##name(CAGE, ARG(0)); }
#define D1N(name) static JS(name) { return s_##name(CAGE, ARG(0), n); }
#define D2(name) static JS(name) { return s_##name(CAGE, ARG(0), ARG(1)); }
#define D1PURE(name) static JS(name) { return s_##name(ARG(0)); }

DS1N(n_tofixed) DS1(n_toprecision) DS1(n_toexponential) DS1(n_string) DS0(n_value)
static JS(n_locale) { return s_n_locale(CAGE, self, ARG(1)); }
D1(g_eval) D1(g_isnan) D1(g_isfinite)
D1PURE(n_isnan) D1PURE(n_isfinite) D1PURE(n_isinteger) D1PURE(n_issafe)
D1N(c_number) D1(c_boolean) DS0(b_value) DS0(b_string)
D0(math_random) D2(math_atan2) D2(math_pow) D2(math_imul)
D1(math_abs) D1(math_floor) D1(math_ceil) D1(math_trunc) D1(math_round) D1(math_sign)
D1(math_fround) D1(math_f16round) D1(math_clz32) D1(math_sqrt)
D1(c_big) D2(big_asint) D2(big_asuint) DS1(big_string) DS0(big_value) DS0(big_locale)

/* Variadic Math doors: 2-arg and 3-arg numeric fast paths stay frameless by moving args_in() to COLD slow paths. */
COLD JS(math_max_slow) { u32 at_ = args_in(n, a); FAIL; return s_math_max(CAGE, self, at_, n, (u64)m); }
COLD JS(math_min_slow) { u32 at_ = args_in(n, a); FAIL; return s_math_min(CAGE, self, at_, n, (u64)m); }
COLD JS(math_hypot_slow) { u32 at_ = args_in(n, a); FAIL; return s_math_hypot(CAGE, self, at_, n, (u64)m); }
static JS(math_max) { if (LIKELY(n == 2 && isnum(a[0]) && isnum(a[1]))) return NUMV(js_max(dbl(a[0]), dbl(a[1]))); return math_max_slow(self, n, a, m); }
static JS(math_min) { if (LIKELY(n == 2 && isnum(a[0]) && isnum(a[1]))) return NUMV(js_min(dbl(a[0]), dbl(a[1]))); return math_min_slow(self, n, a, m); }
static JS(math_hypot) {
  if (LIKELY(n == 2 && isnum(a[0]) && isnum(a[1]))) return s_math_hypot2(dbl(a[0]), dbl(a[1]));
  if (n == 3 && isnum(a[0]) && isnum(a[1]) && isnum(a[2])) return s_math_hypot3(dbl(a[0]), dbl(a[1]), dbl(a[2]));
  return math_hypot_slow(self, n, a, m);
}

/* Non-static doors needed by lib_console.c (declared in vm.h). */
JS(g_parsefloat) { return s_g_parsefloat(CAGE, ARG(0)); }
JS(g_parseint) { return s_g_parseint(CAGE, ARG(0), ARG(1)); }

/* Unary libm Math doors: system libm functions cannot be called directly from Laser S without C wrappers. */
#define M1(name, id) static JS(math_##name) { return s_math_libm(CAGE, id, ARG(0)); }
M1(cbrt, 0) M1(log, 1) M1(log2, 2) M1(log10, 3) M1(log1p, 4) M1(exp, 5) M1(expm1, 6)
M1(sin, 7) M1(cos, 8) M1(tan, 9) M1(asin, 10) M1(acos, 11) M1(atan, 12)
M1(sinh, 13) M1(cosh, 14) M1(tanh, 15) M1(asinh, 16) M1(acosh, 17) M1(atanh, 18)

/* PRNG state and OS entropy: Laser S has no mutable module-level globals. */
#ifdef __APPLE__
#define by_chance arc4random_buf
#else
#include <sys/random.h>
static void by_chance(void *p, size_t n) { if (getentropy(p, n)) abort(); }
#endif
f64 math_rand(void) { static u64 s; while (UNLIKELY(!s)) by_chance(&s, 8); s ^= s << 13; s ^= s >> 7; s ^= s << 17; return (f64)(s >> 11) * 0x1p-53; }

/* C API wrappers for BigInt functions called from other C files (vm.h signatures omit Cage*). */
u64 big_from_u64(u64 x) { return s_big_from_u64(CAGE, x); }

/* ---- Registration tables (realm.c calls init_number and init_big) */
void init_number(void) {
  static const struct Def c = { "Number", c_number, 1, D_CTOR }, b = { "Boolean", c_boolean, 1, D_CTOR },
    s[] = { { "isFinite", n_isfinite, 1, D_FN, Q_ANY }, { "isInteger", n_isinteger, 1, D_FN, Q_ANY }, { "isNaN", n_isnan, 1, D_FN, Q_ANY }, { "isSafeInteger", n_issafe, 1, D_FN, Q_ANY, NF_ISSAFE } },
    p[] = { { "toExponential", n_toexponential, 1 }, { "toFixed", n_tofixed, 1 }, { "toLocaleString", n_locale, 0 }, { "toPrecision", n_toprecision, 1 }, { "toString", n_string, 1 }, { "valueOf", n_value, 0 } },
    bp[] = { { "toString", b_string, 0 }, { "valueOf", b_value, 0 } },
    g[] = { { "parseInt", g_parseint, 2, D_FN, Q_TEXT }, { "parseFloat", g_parsefloat, 1, D_FN, Q_TEXT }, { "isNaN", g_isnan, 1, D_FN, Q_TEXT }, { "isFinite", g_isfinite, 1, D_FN, Q_TEXT }, { "eval", g_eval, 1, D_FN } };
  static const struct { const char *name; f64 v; }
    k[] = { { "EPSILON", 0x1p-52 }, { "MAX_SAFE_INTEGER", 9007199254740991.0 }, { "MIN_SAFE_INTEGER", -9007199254740991.0 }, { "MAX_VALUE", 1.7976931348623157e308 }, { "MIN_VALUE", 4.9406564584124654e-324 }, { "NaN", NAN }, { "NEGATIVE_INFINITY", -INFINITY }, { "POSITIVE_INFINITY", INFINITY } },
    mk[] = { { "E", M_E }, { "LN10", M_LN10 }, { "LN2", M_LN2 }, { "LOG10E", M_LOG10E }, { "LOG2E", M_LOG2E }, { "PI", M_PI }, { "SQRT1_2", M_SQRT1_2 }, { "SQRT2", M_SQRT2 } };
#define F(name, len) { #name, math_##name, len }
  static const struct Def mf[] = { { "abs", math_abs, 1, D_FN, Q_NO, NF_ABS }, F(acos, 1), F(acosh, 1), F(asin, 1), F(asinh, 1), { "atan", math_atan, 1, D_FN, Q_NO, NF_ATAN }, F(atanh, 1), F(atan2, 2), { "ceil", math_ceil, 1, D_FN, Q_NO, NF_CEIL }, { "cbrt", math_cbrt, 1, D_FN, Q_NO, NF_CBRT }, F(expm1, 1), { "clz32", math_clz32, 1, D_FN, Q_NO, NF_CLZ32 }, { "cos", math_cos, 1, D_FN, Q_NO, NF_COS }, F(cosh, 1), { "exp", math_exp, 1, D_FN, Q_NO, NF_EXP }, { "floor", math_floor, 1, D_FN, Q_NO, NF_FLOOR }, { "fround", math_fround, 1, D_FN, Q_NO, NF_FROUND }, F(f16round, 1), F(hypot, 2), { "imul", math_imul, 2, D_FN, Q_NO, NF_IMUL }, { "log", math_log, 1, D_FN, Q_NO, NF_LOG },
    F(log1p, 1), { "log2", math_log2, 1, D_FN, Q_NO, NF_LOG2 }, F(log10, 1), { "max", math_max, 2, D_FN, Q_NO, NF_MAX }, { "min", math_min, 2, D_FN, Q_NO, NF_MIN }, { "pow", math_pow, 2, D_FN, Q_NO, NF_POW }, F(random, 0), { "round", math_round, 1, D_FN, Q_NO, NF_ROUND }, F(sign, 1), { "sin", math_sin, 1, D_FN, Q_NO, NF_SIN }, F(sinh, 1), { "sqrt", math_sqrt, 1, D_FN, Q_NO, NF_SQRT }, { "tan", math_tan, 1, D_FN, Q_NO, NF_TAN }, { "tanh", math_tanh, 1, D_FN, Q_NO, NF_TANH }, { "trunc", math_trunc, 1, D_FN, Q_NO, NF_TRUNC } };
  u32 r = ctor(&c, IP(I_NUMBER)); DEFS(r, s); DEFS(IP(I_NUMBER), p); DEFS(IP(I_GLOBAL), g); W.i[I_FISSAFE] = (u32)get(REF(r), REF(word("isSafeInteger"))); W.i[I_FISNAN] = (u32)get(REF(r), REF(word("isNaN")));
  for (u32 i = 0; i < 8; i++) constant(r, k[i].name, NUMV(k[i].v), F_RO | F_HID | F_FIX);
  constant(r, "parseInt", get(REF(IP(I_GLOBAL)), TV(parseInt)), F_HID); constant(r, "parseFloat", get(REF(IP(I_GLOBAL)), TV(parseFloat)), F_HID);
  ctor(&b, IP(I_BOOLEAN)); DEFS(IP(I_BOOLEAN), bp);
  r = space("Math", true); DEFS(r, mf); for (u32 i = 0; i < 8; i++) constant(r, mk[i].name, bits(mk[i].v), F_RO | F_HID | F_FIX);
}

void init_big(void) {
  static const struct Def c = { "BigInt", c_big, 1, D_CTOR }, s[] = { { "asIntN", big_asint, 2 }, { "asUintN", big_asuint, 2 } }, p[] = { { "toString", big_string, 0 }, { "valueOf", big_value, 0 }, { "toLocaleString", big_locale, 0 } };
  DEFS(ctor(&c, IP(I_BIGINT)), s); DEFS(IP(I_BIGINT), p); constant(IP(I_BIGINT), "@@toStringTag", REF(word("BigInt")), F_RO | F_HID);
}
