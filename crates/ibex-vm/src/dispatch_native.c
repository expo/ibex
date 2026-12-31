/*
 * Out-of-line zero-GC-safepoint C fast paths for hot native builtins and private brands.
 * Compiled alongside dispatch.c and linked by both the interpreter and ibex-aot.
 */

#include "dispatch_abi.h"
#include "dispatch_fast_inline.h"
#include "dispatch_string_unit.h"
#if !defined(_WIN32)
#include <time.h>
#endif

extern int ibex_try_replace_ascii_suffix(VmState *vm, uint8_t *cage, const RegExpFastEntry *fe,
    uint64_t source, const uint8_t *bytes, uint32_t len, uint64_t replacement, uint64_t *out);

extern int ibex_try_str_trim_end_fast(VmState *vm, uint8_t *cage, uint64_t slow_this, uint64_t *out_res);
extern int ibex_try_array_flat1_fast(VmState *vm, uint8_t *cage, uint64_t slow_this, const uint64_t *slow_args, uint32_t slow_argc, uint64_t *out_res);
extern int ibex_try_symbol_for_fast(const VmState *vm, uint8_t *cage, const uint64_t *slow_args, uint32_t slow_argc, uint64_t *out_res);
extern int ibex_try_object_create_proto_fast(VmState *vm, uint8_t *cage, uint64_t proto_v, uint64_t *out_res);
extern int ibex_try_regexp_attrs_exec_fast(VmState *vm, uint8_t *cage, uint8_t *re, uint32_t str_off, const uint8_t *sdata, uint32_t slen, uint32_t rli, uint64_t *out_res);
extern int ibex_try_array_splice_fast(VmState *vm, uint8_t *cage, uint64_t slow_this, const uint64_t *slow_args, uint32_t slow_argc, uint64_t *out_res);
extern int ibex_try_string_ctor_f64_fast(VmState *vm, uint8_t *cage, uint64_t a0, uint64_t *out_res);
#ifdef IBEX_JIT
extern int ibex_try_jit_decimal_fast(VmState *vm, uint8_t *cage, uint64_t a0, uint64_t *out_res);
#endif
extern int ibex_try_array_from_fast(VmState *vm, uint8_t *cage, uint64_t slow_this, const uint64_t *slow_args, uint32_t slow_argc, uint64_t *out_res);
extern int ibex_try_str_starts_ends_with_fast(VmState *vm, uint8_t *cage, uint64_t slow_this, const uint64_t *slow_args, uint32_t bid_argc, uint64_t *out_res);
extern int ibex_try_string_at_fast(VmState *vm, uint8_t *cage, uint64_t slow_this, const uint64_t *slow_args, uint32_t slow_argc, uint64_t *out_res);
extern int ibex_try_object_assign_fast(VmState *vm, uint8_t *cage, const uint64_t *slow_args, uint32_t slow_argc, uint64_t *out_res);
extern int ibex_try_array_push_fast(VmState *vm, uint8_t *cage, uint64_t slow_this, const uint64_t *slow_args, uint32_t slow_argc, uint64_t *out_res);
extern int32_t ibex_try_bind(VmState *vm, uint64_t target, const uint64_t *args, uint32_t argc, uint64_t *out);

/* @ref LLP 0007.009#2-register-abi-cap_fast_str_ret_1--hoisted-indexofincludes-cratesibex-vm — bounded byte scans. */
typedef uint8_t IbexBytes16 __attribute__((vector_size(16)));

static inline uint64_t any_byte_bits(IbexBytes16 bytes) {
    uint64_t words[2];
    memcpy(words, &bytes, 16);
    return words[0] | words[1];
}

/* Check both ends of 16 possible matches. No load crosses the last
 * candidate's final byte. Confirm the interior in input order. */
static __attribute__((noinline)) int32_t short_byte_search(const uint8_t *s, uint32_t n,
                                         const uint8_t *q, uint32_t m) {
    uint8_t first = q[0], last = q[m-1];
    uint32_t i = 0, count = n - m + 1;
    for (; i + 16 <= count; i += 16) {
        IbexBytes16 a, b;
        memcpy(&a, s + i, 16);
        memcpy(&b, s + i + m - 1, 16);
        IbexBytes16 hits = (IbexBytes16)((a == first) & (b == last));
        if (any_byte_bits(hits)) {
            for (uint32_t j = 0; j < 16; ++j)
                if (hits[j] && !memcmp(s + i + j + 1, q + 1, m - 2)) return (int32_t)(i + j);
        }
    }
    for (; i < count; ++i) {
        if (s[i] == first && s[i + m - 1] == last && !memcmp(s + i + 1, q + 1, m - 2))
            return (int32_t)i;
    }
    return -1;
}

/* The nursery cursor stays put until all input bytes have proved ASCII.
 * A null output still lets a lowercase input reuse its original string. */
static __attribute__((noinline)) int lower_ascii(const uint8_t *s, uint32_t n, uint8_t *out) {
    uint32_t i = 0;
    IbexBytes16 seen = {0}, changed = {0};
    for (; i + 16 <= n; i += 16) {
        IbexBytes16 bytes;
        memcpy(&bytes, s + i, 16);
        IbexBytes16 letters = (IbexBytes16)((bytes - (uint8_t)'A') < (uint8_t)26);
        seen |= bytes;
        changed |= letters;
        if (out) {
            IbexBytes16 lower = bytes | (letters & (uint8_t)32);
            memcpy(out + i, &lower, 16);
        }
    }
    if (any_byte_bits(seen) & UINT64_C(0x8080808080808080)) return -1;
    int upper = any_byte_bits(changed) != 0;
    for (; i < n; ++i) {
        uint8_t ch = s[i];
        if (ch >= 128) return -1;
        int letter = ch >= 'A' && ch <= 'Z';
        upper |= letter;
        if (out) out[i] = (uint8_t)(ch | (letter << 5));
    }
    return upper;
}

/* @ref LLP 0007.009#2-register-abi-cap_fast_str_ret_1--hoisted-indexofincludes-cratesibex-vm — shared 1-arg 1-byte String.prototype.indexOf/includes fast path */
int ibex_try_str_indexof_1(
    const uint8_t *cage, uint32_t bid, uint64_t tv, uint64_t a0, uint64_t *out_res
) {
    if ((tv & PTAG_MASK) != PTAG_STRING || (a0 & PTAG_MASK) != PTAG_STRING) return 0;
    const uint8_t *sa = cage + (uint32_t)tv, *sb = cage + (uint32_t)a0;
    uint32_t ma, mb; memcpy(&ma, sa, 4); memcpy(&mb, sb, 4);
    if (__builtin_expect((ma & 0x04ffu) != CELL_STRING_INLINE || (mb & 0x04ffu) != CELL_STRING_INLINE, 0)) return 0;
    uint32_t la, lb; memcpy(&la, sa + 12, 4); memcpy(&lb, sb + 12, 4);
    if (__builtin_expect(la > 512u, 0)) return 0;
    int32_t found = -1;
    if (lb == 0u) {
        found = 0;
    } else if (lb >= 2 && lb <= 16 && la >= lb + 15) {
        found = short_byte_search(sa + 16, la, sb + 16, lb);
    } else if (lb <= la) {
        const uint8_t *da = sa + 16, *db = sb + 16;
        uint8_t first = db[0];
        const uint8_t *p = da, *end = da + (la - lb + 1u);
        while (p < end) {
            const uint8_t *hit = (const uint8_t *)memchr(p, first, (size_t)(end - p));
            if (!hit) break;
            if (lb == 1u || memcmp(hit + 1, db + 1, lb - 1u) == 0) { found = (int32_t)(hit - da); break; }
            p = hit + 1;
        }
    }
    *out_res = (bid == BID_STRING_INCLUDES) ? (ETAG_BOOL | (uint64_t)(found >= 0)) : f64_to_u64((double)found);
    return 1;
}

static inline void check_native_args(VmState *vm, uint8_t *cage, uint64_t *out_res) {
    IBEX_ASSERT(vm != NULL && cage != NULL && out_res != NULL);
    IBEX_ASSERT((vm->nursery_ptr & 7u) == 0u && vm->nursery_ptr >= vm->nursery_start && vm->nursery_ptr <= vm->nursery_end);
}

static int ibex_try_str_replace_str_fast(
    VmState *vm, uint8_t *cage, uint64_t slow_this, uint64_t search_v, uint64_t repl_v, uint64_t *out_res
) {
    if (__builtin_expect(vm->gc_stress != 0u, 0)) return 0;
    const uint8_t *sc = cage + (uint32_t)slow_this;
    const uint8_t *pc = cage + (uint32_t)search_v;
    const uint8_t *rc = cage + (uint32_t)repl_v;
    uint32_t smeta, pmeta, rmeta;
    memcpy(&smeta, sc, 4);
    memcpy(&pmeta, pc, 4);
    memcpy(&rmeta, rc, 4);
    if (__builtin_expect(((smeta | pmeta | rmeta) & FLAG_TWO_BYTE) != 0u, 0)) return 0;
    const uint8_t *sdata, *pdata, *rdata;
    uint32_t slen, sbytes, plen, pbytes, rlen, rbytes;
    if (!str_raw_view(vm, cage, sc, smeta, &sdata, &slen, &sbytes)
        || !str_raw_view(vm, cage, pc, pmeta, &pdata, &plen, &pbytes)
        || !str_raw_view(vm, cage, rc, rmeta, &rdata, &rlen, &rbytes)) return 0;
    if (slen > 4096u || plen > 256u || rlen > 4096u) return 0;
    if (rlen > 0u && memchr(rdata, '$', rlen) != NULL) return 0;
    int32_t pos = -1;
    if (plen == 0u) {
        pos = 0;
    } else if (plen > slen) {
        *out_res = slow_this;
        return 1;
    } else if (plen >= 2u && plen <= 16u && slen >= plen + 15u) {
        pos = short_byte_search(sdata, slen, pdata, plen);
    } else {
        uint8_t first = pdata[0];
        const uint8_t *p = sdata, *end = sdata + (slen - plen + 1u);
        while (p < end) {
            const uint8_t *hit = (const uint8_t *)memchr(p, first, (size_t)(end - p));
            if (!hit) break;
            if (plen == 1u || memcmp(hit + 1, pdata + 1, plen - 1u) == 0) {
                pos = (int32_t)(hit - sdata);
                break;
            }
            p = hit + 1;
        }
    }
    if (pos < 0) {
        *out_res = slow_this;
        return 1;
    }
    uint32_t upos = (uint32_t)pos;
    uint32_t out_len = slen - plen + rlen;
    if (out_len > 1024u) return 0;
    if (out_len == 0u && vm->empty_str != 0u) {
        *out_res = PTAG_STRING | (uint64_t)vm->empty_str;
        return 1;
    }
    if (out_len == 1u) {
        uint8_t ch = upos > 0u ? sdata[0] : (rlen > 0u ? rdata[0] : sdata[upos + plen]);
        if (ch < 128u && vm->ascii_chars[ch] != 0u) {
            *out_res = PTAG_STRING | (uint64_t)vm->ascii_chars[ch];
            return 1;
        }
    }
    uint32_t sz = (16u + out_len + 7u) & ~7u;
    if (__builtin_expect(vm->nursery_ptr + sz > vm->nursery_end, 0)) return 0;
    uint32_t off = vm->nursery_ptr;
    vm->nursery_ptr = off + sz;
    uint8_t *dst = cage + off;
    uint64_t hdr0 = (uint64_t)CELL_STRING_INLINE | ((uint64_t)out_len << 32);
    uint64_t hdr1 = (uint64_t)out_len << 32;
    memcpy(dst, &hdr0, 8);
    memcpy(dst + 8, &hdr1, 8);
    uint8_t *cur = dst + 16;
    if (upos > 0u) { memcpy(cur, sdata, upos); cur += upos; }
    if (rlen > 0u) { memcpy(cur, rdata, rlen); cur += rlen; }
    uint32_t tail = slen - upos - plen;
    if (tail > 0u) memcpy(cur, sdata + upos + plen, tail);
    *out_res = PTAG_STRING | (uint64_t)off;
    return 1;
}

/* @ref LLP 0003#2 — constant builtin and arity for direct dispatch,
 * same matcher and bailout rules for the general native router. */
#include "dispatch_regexp_scan.h"
#include "dispatch_native_regexp.h"

#define IBEX_NATIVE_NAME ibex_try_call_native_fast
#define IBEX_NATIVE_PARAMETERS (VmState *vm, uint8_t *cage, uint32_t bid, uint64_t slow_this, \
                                const uint64_t *slow_args, uint32_t slow_argc, uint64_t *out_res)
#define IBEX_NATIVE_ARGUMENTS(id_) (vm, cage, (id_), slow_this, slow_args, slow_argc, out_res)
#include "dispatch_native_table.h"

IBEX_NATIVE_BODY int ibex_try_call_native_body IBEX_NATIVE_PARAMETERS;

IBEX_NATIVE_ROUTER {
    check_native_args(vm, cage, out_res);
    if (bid >= BID_MATH_ABS && bid <= BID_MATH_CLZ32) {
        switch (bid) {
        case BID_MATH_IMUL:
            if (slow_argc >= 2u && slow_args[0] < FIRST_TAG_BITS && slow_args[1] < FIRST_TAG_BITS) {
                int32_t ia = js_to_i32(u64_to_f64(slow_args[0])), ib = js_to_i32(u64_to_f64(slow_args[1]));
                *out_res = f64_to_u64((double)(int32_t)((uint32_t)ia * (uint32_t)ib));
                return 1;
            }
            return 0;
        case BID_MATH_CLZ32:
            if (slow_argc >= 1u && slow_args[0] < FIRST_TAG_BITS) {
                uint32_t u = (uint32_t)js_to_i32(u64_to_f64(slow_args[0]));
                *out_res = f64_to_u64((double)(u == 0u ? 32u : (uint32_t)__builtin_clz(u)));
                return 1;
            }
            return 0;
        case BID_MATH_POW:
            if (slow_argc >= 2u && slow_args[0] < FIRST_TAG_BITS && slow_args[1] < FIRST_TAG_BITS) {
                double x = u64_to_f64(slow_args[0]), y = u64_to_f64(slow_args[1]), r;
                if (y != y) r = NAN;
                else if (y == 0.0) r = 1.0;
                else if (x != x) r = NAN;
                else if (fabs(x) == 1.0 && isinf(y)) r = NAN;
                else if (y == 2.0) r = x * x;
                else if (y == 0.5) r = (x == 0.0) ? 0.0 : (isinf(x) && x < 0.0 ? INFINITY : sqrt(x));
                else r = pow(x, y);
                *out_res = f64_to_u64(r);
                return 1;
            }
            return 0;
        case BID_MATH_MIN:
        case BID_MATH_MAX:
            if (slow_argc >= 1u && slow_argc <= 8u) {
                for (uint32_t _i = 0; _i < slow_argc; _i++) {
                    if (slow_args[_i] >= FIRST_TAG_BITS) return 0;
                }
                uint64_t out = slow_args[0];
                double cur = u64_to_f64(out);
                if (cur != cur) { *out_res = CANONICAL_NAN_BITS; return 1; }
                for (uint32_t _i = 1; _i < slow_argc; _i++) {
                    uint64_t av = slow_args[_i];
                    double d = u64_to_f64(av);
                    if (d != d) { *out_res = CANONICAL_NAN_BITS; return 1; }
                    if (cur == 0.0 && d == 0.0) {
                        out = (bid == BID_MATH_MIN) ? (out | av) : (out & av);
                        cur = u64_to_f64(out);
                    } else if ((bid == BID_MATH_MIN) ? (d < cur) : (d > cur)) {
                        out = av; cur = d;
                    }
                }
                *out_res = out;
                return 1;
            }
            return 0;
        default:
            return slow_argc >= 1u && inline_unary_math(bid, slow_args[0], out_res);
        }
    }
    if (bid == BID_MATH_ATAN2 && slow_argc >= 2u && slow_args[0] < FIRST_TAG_BITS && slow_args[1] < FIRST_TAG_BITS) {
        *out_res = f64_to_u64(atan2(u64_to_f64(slow_args[0]), u64_to_f64(slow_args[1])));
        return 1;
    }
    if (bid == BID_MATH_SIGN && slow_argc >= 1u && slow_args[0] < FIRST_TAG_BITS) {
        double x = u64_to_f64(slow_args[0]);
        *out_res = f64_to_u64((x != x || x == 0.0) ? x : (x > 0.0 ? 1.0 : -1.0));
        return 1;
    }
    if (bid == BID_MATH_HYPOT && slow_argc == 2u && slow_args[0] < FIRST_TAG_BITS && slow_args[1] < FIRST_TAG_BITS) {
        double x = u64_to_f64(slow_args[0]), y = u64_to_f64(slow_args[1]);
        *out_res = f64_to_u64((isinf(x) || isinf(y)) ? INFINITY : hypot(x, y));
        return 1;
    }
    switch (bid) {
    case BID_STRING_CHAR_AT:
    case BID_STRING_CHAR_CODE_AT:
        return inline_string_unit(vm, cage, slow_this, bid,
                                  slow_argc ? slow_args[0] : ETAG_UNDEFINED, out_res);
    case BID_NUMBER_IS_FINITE:
    case BID_NUMBER_IS_INTEGER:
    case BID_NUMBER_IS_SAFE_INTEGER:
    case BID_NUMBER_IS_NAN: {
        int ok = 0;
        if (slow_argc && slow_args[0] < FIRST_TAG_BITS) {
            double d = u64_to_f64(slow_args[0]);
            if (bid == BID_NUMBER_IS_NAN) ok = d != d;
            else if (bid == BID_NUMBER_IS_FINITE) ok = isfinite(d);
            else ok = isfinite(d) && trunc(d) == d &&
                      (bid != BID_NUMBER_IS_SAFE_INTEGER || fabs(d) <= 9007199254740991.0);
        }
        *out_res = ok ? ETAG_TRUE : ETAG_FALSE;
        return 1;
    }
    case BID_MAP_GET: case BID_MAP_HAS: case BID_SET_HAS:
        if (__builtin_expect(slow_argc <= 0xffffu, 1))
            return ibex_try_coll_lookup_fast(vm, cage, slow_this, slow_args, (bid << 16) | slow_argc, out_res);
        return 0;
    case BID_OBJECT_PROTO_HAS_OWN: case BID_OBJECT_HAS_OWN:
        if (__builtin_expect(slow_argc <= 0xffffu, 1))
            return ibex_try_has_own_fast(vm, cage, slow_this, slow_args, (bid << 16) | slow_argc, out_res);
        return 0;
    case BID_STRING_STARTS_WITH: case BID_STRING_ENDS_WITH:
        if (__builtin_expect(slow_argc <= 0xffffu, 1))
            return ibex_try_str_starts_ends_with_fast(vm, cage, slow_this, slow_args, (bid << 16) | slow_argc, out_res);
        return 0;
    case BID_ARRAY_PUSH:
        return ibex_try_array_push_fast(vm, cage, slow_this, slow_args, slow_argc, out_res);
    case BID_ARRAY_SLICE:
        return ibex_try_array_slice_fast(vm, cage, slow_this, slow_args, slow_argc, out_res);
    case BID_OBJECT_ASSIGN:
        return ibex_try_object_assign_fast(vm, cage, slow_args, slow_argc, out_res);
    case BID_MAP_SET: case BID_MAP_DELETE:
    case BID_SET_ADD: case BID_SET_DELETE:
    case BID_MAP_CTOR: case BID_SET_CTOR: case BID_WEAKMAP_CTOR:
    case BID_ITERATOR_NEXT:
        return ibex_try_call_coll_fast(vm, cage, bid, slow_this, slow_args, slow_argc, out_res);
    case BID_MAP_KEYS: case BID_MAP_VALUES: case BID_MAP_ENTRIES:
    case BID_SET_VALUES: case BID_ARRAY_VALUES:
        return ibex_try_coll_iter_create_fast(vm, cage, bid, slow_this, out_res);
    case BID_PROMISE_THEN:
        return ibex_try_promise_then_fast(vm, cage, slow_this, slow_args, slow_argc, out_res);
    case BID_STRING_AT:
        return ibex_try_string_at_fast(vm, cage, slow_this, slow_args, slow_argc, out_res);
    case BID_ARRAY_FILL:
    case BID_ARRAY_SHIFT: case BID_STRING_FROM_CHAR_CODE: case BID_FUNCTION_APPLY:
    case BID_PROMISE_RESOLVE: case BID_REFLECT_GET: case BID_DECODE_URI_COMPONENT:
    case BID_WEAKMAP_GET: case BID_WEAKMAP_SET: case BID_WEAKMAP_HAS: case BID_WEAKSET_HAS:
        return ibex_try_call_extra_fast(vm, cage, bid, slow_this, slow_args, slow_argc, out_res);
    case BID_PARSE_FLOAT: case BID_GLOBAL_IS_FINITE: case BID_ARRAY_CONCAT:
    case BID_NUMBER_CTOR: case BID_BOOLEAN_CTOR: case BID_NUMBER_TO_FIXED:
    case BID_TYPED_ARRAY_FILL: case BID_TYPED_ARRAY_SUBARRAY: case BID_TYPED_ARRAY_SET:
    case BID_REGEXP_TEST: case BID_STRING_MATCH: case BID_STRING_SEARCH: case BID_REFLECT_APPLY: case BID_STRING_LAST_INDEX_OF:
    case BID_STRING_TRIM_START: case BID_ARRAY_BUFFER_IS_VIEW: case BID_STRING_LOCALE_COMPARE:
    case BID_STRING_VALUE_OF: case BID_STRING_SUBSTR:
        return ibex_try_call_w16_fast(vm, cage, bid, slow_this, slow_args, slow_argc, out_res);
    case BID_ARRAY_UNSHIFT: return ibex_try_array_unshift_fast(vm, cage, slow_this, slow_args, slow_argc, out_res);
    case BID_ARRAY_SPLICE: return ibex_try_array_splice_fast(vm, cage, slow_this, slow_args, slow_argc, out_res);
    case BID_ARRAY_FLAT: return ibex_try_array_flat1_fast(vm, cage, slow_this, slow_args, slow_argc, out_res);
    case BID_ARRAY_FROM: return ibex_try_array_from_fast(vm, cage, slow_this, slow_args, slow_argc, out_res);
    case BID_STRING_TRIM_END: return ibex_try_str_trim_end_fast(vm, cage, slow_this, out_res);
    case BID_SYMBOL_FOR: return ibex_try_symbol_for_fast(vm, cage, slow_args, slow_argc, out_res);
    case BID_MAP_CLEAR: case BID_SET_CLEAR: return ibex_try_coll_clear_fast(vm, cage, bid, slow_this, out_res);
    case BID_DATE_NOW:
#if !defined(_WIN32)
        if (__builtin_expect(vm->date_now_system != 0u, 1)) {
            struct timespec ts;
            if (__builtin_expect(clock_gettime(CLOCK_REALTIME, &ts) == 0 && ts.tv_sec >= 0, 1)) {
                int64_t ms = (int64_t)ts.tv_sec * 1000 + (int64_t)(ts.tv_nsec / 1000000);
                *out_res = f64_to_u64((double)ms);
                return 1;
            }
        }
#endif
        return 0;
    case BID_DATAVIEW_GET_INT8: case BID_DATAVIEW_GET_UINT8: case BID_DATAVIEW_GET_INT16: case BID_DATAVIEW_GET_UINT16:
    case BID_DATAVIEW_GET_INT32: case BID_DATAVIEW_GET_UINT32: case BID_DATAVIEW_GET_FLOAT32: case BID_DATAVIEW_GET_FLOAT64:
    case BID_DATAVIEW_SET_INT8: case BID_DATAVIEW_SET_UINT8: case BID_DATAVIEW_SET_INT16: case BID_DATAVIEW_SET_UINT16:
    case BID_DATAVIEW_SET_INT32: case BID_DATAVIEW_SET_UINT32: case BID_DATAVIEW_SET_FLOAT32: case BID_DATAVIEW_SET_FLOAT64:
        return ibex_call_dataview_fast_ool(vm, cage, bid, slow_this, slow_args, slow_argc, out_res);
    default:
        return ibex_try_call_native_body(vm, cage, bid, slow_this, slow_args, slow_argc, out_res);
    }
}

IBEX_NATIVE_BODY int ibex_try_call_native_body IBEX_NATIVE_PARAMETERS {
    switch (bid) {
    case BID_FUNCTION_CALL: if ((slow_this & PTAG_MASK) == PTAG_OBJECT) {
        const uint8_t *fn_c = cage + (uint32_t)slow_this;
        uint64_t fhdr; memcpy(&fhdr, fn_c, 8);
        if (((uint32_t)fhdr & 0xffu) == CELL_NATIVE_FN) {
            uint32_t nbid = (uint32_t)(fhdr >> 32);
            if (nbid != BID_FUNCTION_CALL && nbid != BID_FUNCTION_APPLY && nbid != BID_INVOKE_EXTERNAL_NATIVE && nbid != BID_INVOKE_HOST_CAP) {
                uint64_t new_this = (slow_argc >= 1u) ? slow_args[0] : ETAG_UNDEFINED;
                const uint64_t *new_args = (slow_argc > 1u) ? (slow_args + 1) : NULL;
                uint32_t new_argc = (slow_argc > 1u) ? (slow_argc - 1u) : 0u;
                return ibex_try_call_native_fast(vm, cage, nbid, new_this, new_args, new_argc, out_res);
            }
        }
    } return 0;
    case BID_FUNCTION_BIND: return ibex_try_bind(vm, slow_this, slow_args, slow_argc, out_res);
    case BID_RETURN_THIS: {
        *out_res = slow_this;
        return 1;
    } break; case BID_STRING_FROM_CHAR_CODE: if (slow_argc == 1u && slow_args[0] < FIRST_TAG_BITS) {
        uint16_t u = (uint16_t)(uint32_t)js_to_i32(u64_to_f64(slow_args[0]));
        if (u < 128u && vm->ascii_chars[u] != 0u) {
            *out_res = PTAG_STRING | (uint64_t)vm->ascii_chars[u];
            return 1;
        }
    } break; case BID_STRING_CTOR: if (slow_argc <= 1u) {
        if (inline_try_string_ctor_fast(vm, cage, slow_args, slow_argc, out_res)) return 1;
        if (slow_argc == 1u && ibex_try_string_ctor_f64_fast(vm, cage, slow_args[0], out_res)) return 1;
    } break; case BID_ARRAY_CTOR: if (slow_argc <= 1u) {
        if (inline_try_array_ctor_fast(vm, cage, slow_args, slow_argc, out_res)) return 1;
    } break; case BID_STRING_SPLIT: if (slow_argc == 1u) {
        if (inline_try_str_split_fast(vm, cage, slow_this, slow_args[0], out_res)) return 1;
    } break; case BID_ARRAY_FOR_EACH: case BID_ARRAY_SOME: case BID_ARRAY_EVERY: if (slow_argc >= 1u
        && (slow_this & PTAG_MASK) == PTAG_OBJECT && (slow_args[0] & PTAG_MASK) == PTAG_OBJECT) {
        /* @ref LLP 0007.020#25-mapset212-nursery-growth-new-setarray-unicode-class-stringsplit68-gvalpval--arraymap39-dispatch_collc-dispatch_fast_w18c-dispatch_callincc-dispatch_nativec-regexp_fastrs-regexp_es2024rs-fast_pathsrs — 0-length C fast path for Array.prototype.{forEach,some,every} */
        uint64_t ahdr; memcpy(&ahdr, cage + (uint32_t)slow_this, 8);
        uint8_t ck; memcpy(&ck, cage + (uint32_t)slow_args[0], 1);
        if (((uint32_t)ahdr & 0xffu) == CELL_ARRAY && (uint32_t)(ahdr >> 32) == 0u
            && (ck == CELL_CLOSURE || ck == CELL_NATIVE_FN)) {
            *out_res = (bid == BID_ARRAY_SOME) ? ETAG_FALSE : ((bid == BID_ARRAY_EVERY) ? ETAG_TRUE : ETAG_UNDEFINED);
            return 1;
        }
    } break; case BID_ARRAY_AT: if (slow_argc == 1u
        && (slow_this & PTAG_MASK) == PTAG_OBJECT
        && slow_args[0] < FIRST_TAG_BITS) {
        /* Array.prototype.at(i) inline C fast path for packed/holey dense arrays */
        const uint8_t *arr = cage + (uint32_t)slow_this;
        uint64_t ahdr; memcpy(&ahdr, arr, 8);
        uint32_t ameta = (uint32_t)ahdr;
        uint32_t alen = (uint32_t)(ahdr >> 32);
        uint32_t st_off;
        memcpy(&st_off, arr + 12, 4);
        if (__builtin_expect((ameta & 0xffu) == CELL_ARRAY && (ameta & FLAG_ARRAY_HAS_INDEX_PROPS) == 0u, 1)) {
            double d = u64_to_f64(slow_args[0]);
            if (d == d && d >= -2147483648.0 && d <= 2147483647.0) {
                int64_t k = (int64_t)(int32_t)d;
                if (k < 0) k += (int64_t)alen;
                if (k < 0 || k >= (int64_t)alen) {
                    *out_res = ETAG_UNDEFINED;
                    return 1;
                }
                if (__builtin_expect(st_off != 0u, 1)) {
                    uint32_t idx = (uint32_t)k;
                    uint16_t ek = (uint16_t)(ameta >> 16);
                    const uint8_t *st = cage + st_off;
                    uint32_t slen; memcpy(&slen, st + 8, 4);
                    if (idx < slen) {
                        if (ek == 0u) {
                            double dv; memcpy(&dv, st + 16 + (size_t)idx * 8u, 8);
                            *out_res = f64_to_u64(dv);
                            return 1;
                        } else {
                            uint32_t sv; memcpy(&sv, st + 16 + (size_t)idx * 4u, 4);
                            if (sv != SV_EMPTY) {
                                *out_res = unpack_sv(cage, sv);
                                return 1;
                            }
                        }
                    }
                }
            }
        }
    } break; case BID_ARRAY_IS_ARRAY: {
        /* Array.isArray(x) inline C fast path (falls back to Rust only for nested/revoked Proxy) */
        if (slow_argc == 0u) { *out_res = ETAG_FALSE; return 1; }
        if (inline_try_array_is_array(vm, cage, slow_args[0], out_res)) return 1;
        uint32_t obj_off = (uint32_t)slow_args[0];
        uint32_t revoked, target;
        memcpy(&revoked, cage + obj_off + 4, 4);
        memcpy(&target, cage + obj_off + 8, 4);
        if (revoked == 0u && target != 0u) {
            uint8_t tk = cage[target];
            if (tk != CELL_PROXY) {
                *out_res = (tk == CELL_ARRAY || target == vm->array_proto) ? ETAG_TRUE : ETAG_FALSE;
                return 1;
            }
        }
    } break; case BID_STRING_TO_LOWER: if ((slow_this & PTAG_MASK) == PTAG_STRING) {
        /* String.prototype.toLowerCase() inline C fast path for ASCII */
        const uint8_t *sc = cage + (uint32_t)slow_this;
        uint32_t smeta; memcpy(&smeta, sc, 4);
        const uint8_t *sdata; uint32_t slen, sbytes;
        if ((smeta & FLAG_TWO_BYTE) == 0u && str_raw_view(vm, cage, sc, smeta, &sdata, &slen, &sbytes) && slen <= 4096u) {
            uint32_t off = vm->nursery_ptr, sz = (16u + slen + 7u) & ~7u;
            uint8_t *dst = !vm->gc_stress && slen <= 256u && off <= vm->nursery_end &&
                sz <= vm->nursery_end - off ? cage + off : NULL;
            int upper = lower_ascii(sdata, slen, dst ? dst + 16 : NULL);
            if (!upper) {
                *out_res = slow_this;
                return 1;
            }
            if (upper > 0 && dst) {
                uint64_t header[2] = {CELL_STRING_INLINE | ((uint64_t)slen << 32), (uint64_t)slen << 32};
                memcpy(dst, header, 16);
                vm->nursery_ptr = off + sz;
                *out_res = PTAG_STRING | (uint64_t)off;
                return 1;
            }
        }
    } break; case BID_STRING_INCLUDES: case BID_STRING_INDEX_OF: if (slow_argc == 1u && ibex_try_str_indexof_1(cage, bid, slow_this, slow_args[0], out_res)) return 1; if ((slow_argc == 1u || slow_argc == 2u)
        && (slow_this & PTAG_MASK) == PTAG_STRING
        && (slow_args[0] & PTAG_MASK) == PTAG_STRING
        && (slow_argc == 1u || slow_args[1] < FIRST_TAG_BITS || slow_args[1] == ETAG_UNDEFINED)) {
        /* String.prototype.includes / indexOf 1..2-arg inline C fast path for 1-byte strings */
        const uint8_t *sa = cage + (uint32_t)slow_this;
        const uint8_t *sb = cage + (uint32_t)slow_args[0];
        uint32_t ma, mb; memcpy(&ma, sa, 4); memcpy(&mb, sb, 4);
        const uint8_t *da, *db; uint32_t la, lb, ba, bb;
        uint32_t max_la = (vm->fuel_remaining_u64 == UINT64_MAX) ? 524288u : 4096u;
        if ((mb & FLAG_TWO_BYTE) == 0u
            && str_raw_view(vm, cage, sa, ma, &da, &la, &ba) && str_raw_view(vm, cage, sb, mb, &db, &lb, &bb)
            && la <= max_la) {
            uint32_t from = 0u; int ok_from = 1;
            if (slow_argc == 2u && slow_args[1] != ETAG_UNDEFINED) {
                double fd = u64_to_f64(slow_args[1]);
                if (fd != fd || fd <= 0.0) from = 0u;
                else if (fd >= (double)la) from = la;
                else if (fd <= 2147483647.0) from = (uint32_t)(int32_t)fd;
                else ok_from = 0;
            }
            if (ok_from) {
                int32_t found = -1;
                if (lb == 0u) {
                    found = (int32_t)from;
                } else if (from + lb <= la) {
                    uint8_t first = db[0];
                    if ((ma & FLAG_TWO_BYTE) == 0u) {
                        const uint8_t *p = da + from;
                        const uint8_t *end = da + (la - lb + 1u);
                        while (p < end) {
                            const uint8_t *hit = (const uint8_t *)memchr(p, first, (size_t)(end - p));
                            if (!hit) break;
                            if (lb == 1u || memcmp(hit + 1, db + 1, lb - 1u) == 0) {
                                found = (int32_t)(hit - da);
                                break;
                            }
                            p = hit + 1;
                        }
                    } else {
                        uint32_t limit = la - lb + 1u;
                        for (uint32_t _i = from; _i < limit; _i++) {
                            uint16_t u0; memcpy(&u0, da + (size_t)_i * 2u, 2);
                            if (u0 == (uint16_t)first) {
                                int eq = 1;
                                for (uint32_t _j = 1u; _j < lb; _j++) {
                                    uint16_t uj; memcpy(&uj, da + (size_t)(_i + _j) * 2u, 2);
                                    if (uj != (uint16_t)db[_j]) { eq = 0; break; }
                                }
                                if (eq) { found = (int32_t)_i; break; }
                            }
                        }
                    }
                }
                *out_res = (bid == BID_STRING_INCLUDES)
                    ? (ETAG_BOOL | (uint64_t)(found >= 0))
                    : f64_to_u64((double)found);
                return 1;
            }
        }
    } break; case BID_STRING_SLICE: case BID_STRING_SUBSTRING: if (!vm->gc_stress
        && (slow_this & PTAG_MASK) == PTAG_STRING
        && slow_argc >= 1u && slow_argc <= 2u
        && (slow_args[0] < FIRST_TAG_BITS || slow_args[0] == ETAG_UNDEFINED)
        && (slow_argc == 1u || slow_args[1] < FIRST_TAG_BITS || slow_args[1] == ETAG_UNDEFINED)) {
        /* String.prototype.slice(62) / substring(63) C fast path (1-byte & 2-byte, inline <= 64, zero-copy slice > 64) */
        const uint8_t *sc = cage + (uint32_t)slow_this;
        uint32_t smeta; memcpy(&smeta, sc, 4);
        const uint8_t *sdata; uint32_t slen, sbytes;
        if (str_raw_view(vm, cage, sc, smeta, &sdata, &slen, &sbytes)) {
            uint32_t two_b = smeta & FLAG_TWO_BYTE;
            uint32_t shift = two_b ? 1u : 0u;
            int32_t ilen = (int32_t)slen, s0 = 0, e0 = ilen, ok = 1;
            int is_sub = (bid == BID_STRING_SUBSTRING);
            if (slow_args[0] != ETAG_UNDEFINED) {
                double d0 = u64_to_f64(slow_args[0]);
                if (d0 != d0) s0 = 0;
                else if (d0 >= -2147483648.0 && d0 <= 2147483647.0) {
                    s0 = (int32_t)d0;
                    if (is_sub) { if (s0 < 0) s0 = 0; else if (s0 > ilen) s0 = ilen; }
                    else { if (s0 < 0) { s0 += ilen; if (s0 < 0) s0 = 0; } else if (s0 > ilen) s0 = ilen; }
                } else ok = 0;
            }
            if (ok && slow_argc == 2u && slow_args[1] != ETAG_UNDEFINED) {
                double d1 = u64_to_f64(slow_args[1]);
                if (d1 != d1) e0 = 0;
                else if (d1 >= -2147483648.0 && d1 <= 2147483647.0) {
                    e0 = (int32_t)d1;
                    if (is_sub) { if (e0 < 0) e0 = 0; else if (e0 > ilen) e0 = ilen; }
                    else { if (e0 < 0) { e0 += ilen; if (e0 < 0) e0 = 0; } else if (e0 > ilen) e0 = ilen; }
                } else ok = 0;
            }
            if (ok) {
                if (is_sub && s0 > e0) { int32_t tmp = s0; s0 = e0; e0 = tmp; }
                if (s0 == 0 && e0 == ilen) { *out_res = slow_this; return 1; }
                if (e0 <= s0) {
                    if (vm->empty_str != 0u) { *out_res = PTAG_STRING | (uint64_t)vm->empty_str; return 1; }
                } else {
                    uint32_t nlen = (uint32_t)(e0 - s0);
                    if (nlen == 1u) {
                        uint16_t ch = two_b ? (uint16_t)(sdata[(size_t)s0 * 2u] | ((uint16_t)sdata[(size_t)s0 * 2u + 1u] << 8)) : (uint16_t)sdata[s0];
                        if (ch < 128u && vm->ascii_chars[ch] != 0u) {
                            *out_res = PTAG_STRING | (uint64_t)vm->ascii_chars[ch];
                            return 1;
                        }
                    }
                    uint32_t nbytes = nlen << shift;
                    if (two_b && nlen <= 64u) {
                        const uint8_t *src2 = sdata + ((size_t)(uint32_t)s0 << 1u);
                        uint16_t or_all = 0u;
                        for (uint32_t _i = 0; _i < nlen; _i++) {
                            uint16_t u; memcpy(&u, src2 + (size_t)_i * 2u, 2);
                            or_all |= u;
                        }
                        if (or_all <= 0xffu) {
                            uint32_t sz1 = (16u + nlen + 7u) & ~7u;
                            if (__builtin_expect(vm->nursery_ptr + sz1 <= vm->nursery_end, 1)) {
                                uint32_t off = vm->nursery_ptr; vm->nursery_ptr = off + sz1;
                                uint8_t *dst = cage + off;
                                uint64_t hdr0 = (uint64_t)CELL_STRING_INLINE | ((uint64_t)nlen << 32);
                                uint64_t hdr1 = (uint64_t)nlen << 32;
                                memcpy(dst, &hdr0, 8); memcpy(dst + 8, &hdr1, 8);
                                uint8_t *o1 = dst + 16;
                                for (uint32_t _i = 0; _i < nlen; _i++) o1[_i] = src2[(size_t)_i * 2u];
                                *out_res = PTAG_STRING | (uint64_t)off; return 1;
                            }
                        }
                    }
                    if (nbytes <= 64u) {
                        uint32_t sz = (16u + nbytes + 7u) & ~7u;
                        if (__builtin_expect(vm->nursery_ptr + sz <= vm->nursery_end, 1)) {
                            uint32_t off = vm->nursery_ptr; vm->nursery_ptr = off + sz;
                            uint8_t *dst = cage + off;
                            uint64_t hdr0 = (uint64_t)(CELL_STRING_INLINE | two_b) | ((uint64_t)nlen << 32);
                            uint64_t hdr1 = (uint64_t)nbytes << 32;
                            memcpy(dst, &hdr0, 8); memcpy(dst + 8, &hdr1, 8);
                            memcpy(dst + 16, sdata + ((size_t)(uint32_t)s0 << shift), nbytes);
                            *out_res = PTAG_STRING | (uint64_t)off; return 1;
                        }
                    } else if (__builtin_expect(vm->nursery_ptr + 24u <= vm->nursery_end, 1)) {
                        uint32_t parent_off = (uint32_t)slow_this, base_off = 0u;
                        if ((smeta & 0xffu) == CELL_STRING_SLICE) {
                            memcpy(&base_off, sc + 12, 4); memcpy(&parent_off, sc + 20, 4);
                        }
                        uint32_t off = vm->nursery_ptr; vm->nursery_ptr = off + 24u;
                        uint8_t *dst = cage + off;
                        uint64_t hdr0 = (uint64_t)(CELL_STRING_SLICE | two_b) | ((uint64_t)nlen << 32);
                        uint64_t hdr1 = ((uint64_t)(base_off + ((uint32_t)s0 << shift))) << 32;
                        uint64_t hdr2 = (uint64_t)nbytes | ((uint64_t)parent_off << 32);
                        memcpy(dst, &hdr0, 8); memcpy(dst + 8, &hdr1, 8); memcpy(dst + 16, &hdr2, 8);
                        *out_res = PTAG_STRING | (uint64_t)off; return 1;
                    }
                }
            }
        }
    } break; case BID_STRING_REPEAT: if (!vm->gc_stress && (slow_this & PTAG_MASK) == PTAG_STRING
        && slow_argc == 1u && slow_args[0] < FIRST_TAG_BITS) {
        /* String.prototype.repeat(n) C fast path for 1-byte strings <= 512B */
        double nd = u64_to_f64(slow_args[0]);
        if (nd == nd && nd >= 0.0 && nd <= 512.0 && (double)(uint32_t)nd == nd) {
            uint32_t cnt = (uint32_t)nd;
            const uint8_t *sc = cage + (uint32_t)slow_this;
            uint32_t smeta; memcpy(&smeta, sc, 4);
            const uint8_t *sdata; uint32_t slen, sbytes;
            if ((smeta & FLAG_TWO_BYTE) == 0u && str_raw_view(vm, cage, sc, smeta, &sdata, &slen, &sbytes)) {
                if (cnt == 0u || slen == 0u) {
                    if (vm->empty_str != 0u) { *out_res = PTAG_STRING | (uint64_t)vm->empty_str; return 1; }
                } else if (cnt == 1u) {
                    *out_res = slow_this; return 1;
                } else {
                    uint64_t tot64 = (uint64_t)cnt * (uint64_t)slen;
                    if (tot64 <= 512ull) {
                        uint32_t tot = (uint32_t)tot64;
                        uint32_t sz = (16u + tot + 7u) & ~7u;
                        if (__builtin_expect(vm->nursery_ptr + sz <= vm->nursery_end, 1)) {
                            uint32_t off = vm->nursery_ptr; vm->nursery_ptr = off + sz;
                            uint8_t *dst = cage + off;
                            uint64_t hdr0 = (uint64_t)(CELL_STRING_INLINE | (smeta & FLAG_STR_ASCII)) | ((uint64_t)tot << 32);
                            uint64_t hdr1 = (uint64_t)tot << 32;
                            memcpy(dst, &hdr0, 8); memcpy(dst + 8, &hdr1, 8);
                            if (slen == 1u) memset(dst + 16, sdata[0], tot);
                            else for (uint32_t _i = 0; _i < cnt; _i++) memcpy(dst + 16 + (size_t)_i * (size_t)slen, sdata, (size_t)slen);
                            *out_res = PTAG_STRING | (uint64_t)off; return 1;
                        }
                    }
                }
            }
        }
    } break; case BID_PARSE_INT: if (slow_argc >= 1u && (slow_args[0] & PTAG_MASK) == PTAG_STRING) {
        /* parseInt(str, radix) C fast path for 1-byte ASCII decimal/hex safe integers */
        int32_t rad = 0; int ok = 1;
        if (slow_argc >= 2u && slow_args[1] != ETAG_UNDEFINED) {
            if (slow_args[1] < FIRST_TAG_BITS) rad = js_to_i32(u64_to_f64(slow_args[1]));
            else ok = 0;
        }
        if (ok && (rad == 0 || (rad >= 2 && rad <= 36))) {
            const uint8_t *sc = cage + (uint32_t)slow_args[0];
            uint32_t smeta; memcpy(&smeta, sc, 4);
            const uint8_t *sdata; uint32_t slen, sbytes;
            if ((smeta & FLAG_TWO_BYTE) == 0u && str_raw_view(vm, cage, sc, smeta, &sdata, &slen, &sbytes)) {
                uint32_t i = 0u;
                while (i < slen) { uint8_t c = sdata[i]; if (c == 0x20u || (c >= 0x09u && c <= 0x0Du) || c == 0xA0u) i++; else break; }
                int neg = 0;
                if (i < slen && (sdata[i] == '+' || sdata[i] == '-')) { neg = (sdata[i] == '-'); i++; }
                if (rad == 0) {
                    if (i + 1u < slen && sdata[i] == '0' && (sdata[i + 1u] == 'x' || sdata[i + 1u] == 'X')) { rad = 16; i += 2u; }
                    else rad = 10;
                } else if (rad == 16 && i + 1u < slen && sdata[i] == '0' && (sdata[i + 1u] == 'x' || sdata[i + 1u] == 'X')) {
                    i += 2u;
                }
                uint64_t acc = 0ull; uint32_t digits = 0u; int overflow = 0;
                while (i < slen) {
                    uint8_t c = sdata[i]; int d = -1;
                    if (c >= '0' && c <= '9') d = c - '0';
                    else if (c >= 'a' && c <= 'z') d = 10 + (c - 'a');
                    else if (c >= 'A' && c <= 'Z') d = 10 + (c - 'A');
                    if (d < 0 || d >= rad) break;
                    digits++;
                    acc = acc * (uint64_t)rad + (uint64_t)d;
                    if (acc > UINT64_C(9007199254740991)) { overflow = 1; break; }
                    i++;
                }
                if (!overflow) {
                    if (digits == 0u) *out_res = CANONICAL_NAN_BITS;
                    else { double dv = (double)acc; if (neg) dv = -dv; *out_res = f64_to_u64(dv); }
                    return 1;
                }
            }
        }
    } break; case BID_OBJECT_CREATE: if (!vm->gc_stress && slow_argc == 1u) {
        if (slow_args[0] == ETAG_NULL && vm->null_proto_shape_id != 0u && vm->nursery_ptr + 32u <= vm->nursery_end) {
            /* Object.create(null) nursery bump-alloc fast path */
            uint32_t off = vm->nursery_ptr; vm->nursery_ptr = off + 32u;
            uint8_t *p = cage + off;
            uint64_t w0 = (uint64_t)(CELL_OBJECT | (4u << 16)) | ((uint64_t)vm->null_proto_shape_id << 32);
            uint64_t w1 = 0ull;
            uint64_t w2 = (uint64_t)SV_EMPTY | ((uint64_t)SV_EMPTY << 32);
            memcpy(p, &w0, 8); memcpy(p + 8, &w1, 8); memcpy(p + 16, &w2, 8); memcpy(p + 24, &w2, 8);
            *out_res = PTAG_OBJECT | (uint64_t)off;
            return 1;
        }
        if ((slow_args[0] & PTAG_MASK) == PTAG_OBJECT
            && ibex_try_object_create_proto_fast(vm, cage, slow_args[0], out_res)) {
            return 1;
        }
    } break; case BID_ARRAY_JOIN: if (!vm->gc_stress && vm->join_active == 0u && slow_argc <= 1u && (slow_this & PTAG_MASK) == PTAG_OBJECT) {
        /* Array.prototype.join(sep) C fast path for dense Latin-1 string/nullish arrays */
        const uint8_t *arr = cage + (uint32_t)slow_this;
        uint64_t ahdr; memcpy(&ahdr, arr, 8);
        uint32_t ameta = (uint32_t)ahdr, alen = (uint32_t)(ahdr >> 32);
        uint32_t st_off, props; memcpy(&st_off, arr + 12, 4); memcpy(&props, arr + 16, 4);
        if (__builtin_expect((ameta & 0xffu) == CELL_ARRAY && (ameta & FLAG_ARRAY_HAS_INDEX_PROPS) == 0u && props == 0u && alen <= 256u, 1)) {
            const uint8_t *sep_p = (const uint8_t *)",";
            uint32_t sep_len = 1u;
            int sep_ok = 1;
            if (slow_argc == 1u && slow_args[0] != ETAG_UNDEFINED) {
                if ((slow_args[0] & PTAG_MASK) == PTAG_STRING) {
                    uint32_t sp_off = (uint32_t)slow_args[0], smeta, su;
                    memcpy(&smeta, cage + sp_off, 4);
                    if ((smeta & FLAG_TWO_BYTE) == 0u && str_raw_view(vm, cage, cage + sp_off, smeta, &sep_p, &su, &sep_len) && sep_len < 1000u) {
                        sep_ok = 1;
                    } else sep_ok = 0;
                } else sep_ok = 0;
            }
            if (sep_ok) {
                if (alen == 0u) {
                    if (vm->nursery_end >= vm->nursery_ptr && vm->nursery_end - vm->nursery_ptr >= 16u) {
                        uint32_t off = vm->nursery_ptr; vm->nursery_ptr = off + 16u;
                        uint64_t h0 = (uint64_t)CELL_STRING_INLINE, h1 = 0ull;
                        memcpy(cage + off, &h0, 8); memcpy(cage + off + 8, &h1, 8);
                        *out_res = PTAG_STRING | (uint64_t)off;
                        return 1;
                    }
                } else if (st_off != 0u && ((uint16_t)(ameta >> 16)) == 0u) {
                    if (ibex_try_array_join_double_fast(vm, cage, cage + st_off, alen, sep_p, sep_len, out_res)) return 1;
                } else if (st_off != 0u && ((uint16_t)(ameta >> 16)) == 1u) {
                    const uint8_t *st = cage + st_off;
                    uint32_t st_cap, st_len; memcpy(&st_cap, st + 4, 4); memcpy(&st_len, st + 8, 4);
                    if (st_len >= alen && st_cap >= alen) {
                        const uint32_t *svs = (const uint32_t *)(st + 16);
                        if (alen == 1u) {
                            uint32_t sv0 = svs[0];
                            if ((sv0 & STAG_MASK) == STAG_STRING) {
                                uint32_t sp0 = sv0 & ~7u;
                                if (sp0 != 0u) {
                                    *out_res = PTAG_STRING | (uint64_t)sp0;
                                    return 1;
                                }
                            } else if ((sv0 & STAG_MASK) == STAG_SMI) {
                                uint8_t nb[12];
                                uint32_t nl = inline_fmt_i32_ascii((int32_t)sv0 >> 3, nb);
                                uint32_t sz = (16u + nl + 7u) & ~7u;
                                if (vm->nursery_end >= vm->nursery_ptr && vm->nursery_end - vm->nursery_ptr >= sz) {
                                    uint32_t off = vm->nursery_ptr; vm->nursery_ptr = off + sz;
                                    uint8_t *dst = cage + off;
                                    uint64_t h0 = (uint64_t)CELL_STRING_INLINE | ((uint64_t)nl << 32), h1 = (uint64_t)nl << 32, z = 0ull;
                                    memcpy(dst + sz - 8u, &z, 8); memcpy(dst, &h0, 8); memcpy(dst + 8, &h1, 8); memcpy(dst + 16, nb, nl);
                                    *out_res = PTAG_STRING | (uint64_t)off;
                                    return 1;
                                }
                            } else if (sv0 == SV_NULL || sv0 == SV_UNDEFINED) {
                                if (vm->nursery_end >= vm->nursery_ptr && vm->nursery_end - vm->nursery_ptr >= 16u) {
                                    uint32_t off = vm->nursery_ptr; vm->nursery_ptr = off + 16u;
                                    uint64_t h0 = (uint64_t)CELL_STRING_INLINE, h1 = 0ull;
                                    memcpy(cage + off, &h0, 8); memcpy(cage + off + 8, &h1, 8);
                                    *out_res = PTAG_STRING | (uint64_t)off;
                                    return 1;
                                }
                            }
                        } else {
                            uint64_t total64 = (uint64_t)sep_len * (uint64_t)(alen - 1u);
                            int all_ok = (total64 <= 2048ull);
                            uint32_t total = all_ok ? (uint32_t)total64 : 0u;
                            for (uint32_t i = 0u; i < alen && all_ok; i++) {
                                uint32_t sv = svs[i];
                                if (sv == SV_NULL || sv == SV_UNDEFINED) continue;
                                if ((sv & STAG_MASK) == STAG_SMI) {
                                    uint8_t nb[12];
                                    uint32_t nl = inline_fmt_i32_ascii((int32_t)sv >> 3, nb);
                                    if (nl > 2048u - total) { all_ok = 0; break; }
                                    total += nl;
                                    continue;
                                }
                                if ((sv & STAG_MASK) != STAG_STRING) { all_ok = 0; break; }
                                uint32_t sp = sv & ~7u;
                                if (sp == 0u) { all_ok = 0; break; }
                                uint32_t em; memcpy(&em, cage + sp, 4);
                                if ((em & FLAG_TWO_BYTE) != 0u) { all_ok = 0; break; }
                                const uint8_t *ep; uint32_t eu, eb;
                                if (!str_raw_view(vm, cage, cage + sp, em, &ep, &eu, &eb)) { all_ok = 0; break; }
                                /* join_reserve charges a piece this long, so leave it to Rust. */
                                if (eb > 2048u - total || sep_len + eb >= 1024u) { all_ok = 0; break; }
                                total += eb;
                            }
                            if (all_ok) {
                                uint32_t sz = (16u + total + 7u) & ~7u;
                                if (vm->nursery_end >= vm->nursery_ptr && vm->nursery_end - vm->nursery_ptr >= sz) {
                                    uint32_t off = vm->nursery_ptr; vm->nursery_ptr = off + sz;
                                    uint8_t *dst = cage + off;
                                    uint64_t h0 = (uint64_t)CELL_STRING_INLINE | ((uint64_t)total << 32);
                                    uint64_t h1 = (uint64_t)total << 32;
                                    uint64_t z = 0ull;
                                    memcpy(dst + sz - 8u, &z, 8);
                                    memcpy(dst, &h0, 8); memcpy(dst + 8, &h1, 8);
                                    uint8_t *out = dst + 16;
                                    for (uint32_t i = 0u; i < alen; i++) {
                                        if (i > 0u && sep_len > 0u) { memcpy(out, sep_p, sep_len); out += sep_len; }
                                        uint32_t sv = svs[i];
                                        if (sv == SV_NULL || sv == SV_UNDEFINED) continue;
                                        if ((sv & STAG_MASK) == STAG_SMI) {
                                            uint8_t nb[12];
                                            uint32_t nl = inline_fmt_i32_ascii((int32_t)sv >> 3, nb);
                                            memcpy(out, nb, nl); out += nl;
                                            continue;
                                        }
                                        uint32_t sp = sv & ~7u;
                                        uint32_t em; memcpy(&em, cage + sp, 4);
                                        const uint8_t *ep; uint32_t eu, eb;
                                        str_raw_view(vm, cage, cage + sp, em, &ep, &eu, &eb);
                                        if (eb > 0u) { memcpy(out, ep, eb); out += eb; }
                                    }
                                    *out_res = PTAG_STRING | (uint64_t)off;
                                    return 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    } break; case BID_ARRAY_INDEX_OF: case BID_ARRAY_INCLUDES: if (slow_argc == 1u && (slow_this & PTAG_MASK) == PTAG_OBJECT) {
        /* Array.prototype.indexOf(37) / includes(38) 1-arg C fast path for dense arrays */
        const uint8_t *arr = cage + (uint32_t)slow_this;
        uint64_t ahdr; memcpy(&ahdr, arr, 8);
        uint32_t ameta = (uint32_t)ahdr, alen = (uint32_t)(ahdr >> 32);
        uint32_t st_off, props; memcpy(&st_off, arr + 12, 4); memcpy(&props, arr + 16, 4);
        if (__builtin_expect((ameta & 0xffu) == CELL_ARRAY && props == 0u && alen <= 4096u, 1)) {
            if (alen == 0u) { *out_res = (bid == BID_ARRAY_INCLUDES) ? ETAG_FALSE : f64_to_u64(-1.0); return 1; }
            uint16_t ek = (uint16_t)(ameta >> 16);
            if (st_off != 0u && ek <= 1u) {
                const uint8_t *st = cage + st_off;
                uint32_t st_len; memcpy(&st_len, st + 8, 4);
                if (st_len >= alen) {
                    uint64_t needle = slow_args[0];
                    int is_inc = (bid == BID_ARRAY_INCLUDES);
                    if (ek == 0u) {
                        if (needle >= FIRST_TAG_BITS) { *out_res = is_inc ? ETAG_FALSE : f64_to_u64(-1.0); return 1; }
                        double nd = u64_to_f64(needle); int n_nan = (nd != nd);
                        const double *ds = (const double *)(st + 16);
                        for (uint32_t _i = 0; _i < alen; _i++) {
                            double d = ds[_i];
                            if (n_nan ? (is_inc && d != d) : (d == nd)) {
                                *out_res = is_inc ? ETAG_TRUE : f64_to_u64((double)_i); return 1;
                            }
                        }
                        *out_res = is_inc ? ETAG_FALSE : f64_to_u64(-1.0); return 1;
                    } else {
                        const uint32_t *svs = (const uint32_t *)(st + 16);
                        if ((needle & PTAG_MASK) == PTAG_STRING) {
                            uint32_t noff = (uint32_t)needle;
                            const uint8_t *ns = cage + noff;
                            uint32_t nmeta; memcpy(&nmeta, ns, 4);
                            const uint8_t *nd; uint32_t nlen, nb;
                            if ((nmeta & FLAG_TWO_BYTE) == 0u && str_raw_view(vm, cage, ns, nmeta, &nd, &nlen, &nb)) {
                                int fb = 0;
                                for (uint32_t _i = 0; _i < alen; _i++) {
                                    uint32_t sv = svs[_i];
                                    if (sv == SV_EMPTY) { fb = 1; break; }
                                    if ((sv & STAG_MASK) == STAG_STRING) {
                                        int eq = str_key_eq_1b(vm, cage, sv, noff, nd, nlen, &fb);
                                        if (fb) break;
                                        if (eq) { *out_res = is_inc ? ETAG_TRUE : f64_to_u64((double)_i); return 1; }
                                    }
                                }
                                if (!fb) { *out_res = is_inc ? ETAG_FALSE : f64_to_u64(-1.0); return 1; }
                            }
                        } else if (needle < FIRST_TAG_BITS) {
                            double nd = u64_to_f64(needle); int n_nan = (nd != nd), fb = 0;
                            for (uint32_t _i = 0; _i < alen; _i++) {
                                uint32_t sv = svs[_i];
                                if (sv == SV_EMPTY) { fb = 1; break; }
                                uint64_t ev = unpack_sv(cage, sv);
                                if (ev < FIRST_TAG_BITS) {
                                    double ed = u64_to_f64(ev);
                                    if (n_nan ? (is_inc && ed != ed) : (ed == nd)) {
                                        *out_res = is_inc ? ETAG_TRUE : f64_to_u64((double)_i); return 1;
                                    }
                                }
                            }
                            if (!fb) { *out_res = is_inc ? ETAG_FALSE : f64_to_u64(-1.0); return 1; }
                        } else if ((needle & PTAG_MASK) != PTAG_BIGINT) {
                            int fb = 0;
                            for (uint32_t _i = 0; _i < alen; _i++) {
                                uint32_t sv = svs[_i];
                                if (sv == SV_EMPTY) { fb = 1; break; }
                                if (unpack_sv(cage, sv) == needle) {
                                    *out_res = is_inc ? ETAG_TRUE : f64_to_u64((double)_i); return 1;
                                }
                            }
                            if (!fb) { *out_res = is_inc ? ETAG_FALSE : f64_to_u64(-1.0); return 1; }
                        }
                    }
                }
            }
        }
    } break; case BID_ARRAY_POP: if ((slow_this & PTAG_MASK) == PTAG_OBJECT) {
        /* Array.prototype.pop() inline C fast path for dense non-frozen arrays */
        uint8_t *arr = cage + (uint32_t)slow_this;
        uint64_t ahdr; memcpy(&ahdr, arr, 8);
        uint32_t ameta = (uint32_t)ahdr;
        uint32_t alen = (uint32_t)(ahdr >> 32);
        uint32_t st_off;
        memcpy(&st_off, arr + 12, 4);
        if (__builtin_expect((ameta & 0xffu) == CELL_ARRAY && (ameta & (FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS)) == 0u
            && st_off != 0u, 1)) {
            if (alen == 0u) {
                *out_res = ETAG_UNDEFINED;
                return 1;
            }
            uint16_t ek = (uint16_t)(ameta >> 16);
            uint8_t *st = cage + st_off;
            uint32_t st_len; memcpy(&st_len, st + 8, 4);
            uint32_t nl = alen - 1u;
            if (ek == 0u && nl < st_len) {
                double dv; memcpy(&dv, st + 16 + (size_t)nl * 8u, 8);
                memcpy(st + 8, &nl, 4);
                memcpy(arr + 4, &nl, 4);
                *out_res = f64_to_u64(dv);
                return 1;
            } else if (ek == 1u && nl < st_len) {
                uint32_t sv; memcpy(&sv, st + 16 + (size_t)nl * 4u, 4);
                if (__builtin_expect(sv != SV_EMPTY, 1)) {
                    uint32_t emp = SV_EMPTY;
                    memcpy(st + 16 + (size_t)nl * 4u, &emp, 4);
                    memcpy(st + 8, &nl, 4);
                    memcpy(arr + 4, &nl, 4);
                    *out_res = unpack_sv(cage, sv);
                    return 1;
                }
            }
        }
    } break; case BID_GLOBAL_IS_NAN: {
        /* Global isNaN(x) inline C fast path */
        if (slow_argc == 0u) {
            *out_res = ETAG_TRUE;
            return 1;
        }
        uint64_t a0 = slow_args[0];
        if (__builtin_expect(a0 < FIRST_TAG_BITS, 1)) {
            double d = u64_to_f64(a0);
            *out_res = (d != d) ? ETAG_TRUE : ETAG_FALSE;
            return 1;
        }
        if (a0 == ETAG_UNDEFINED) {
            *out_res = ETAG_TRUE;
            return 1;
        }
        if (a0 == ETAG_NULL || a0 == ETAG_FALSE || a0 == ETAG_TRUE) {
            *out_res = ETAG_FALSE;
            return 1;
        }
    } break; case BID_STRING_TRIM: if ((slow_this & PTAG_MASK) == PTAG_STRING) {
        /* String.prototype.trim() inline C fast path for 1-byte Latin-1/ASCII strings */
        const uint8_t *sc = cage + (uint32_t)slow_this;
        uint32_t smeta; memcpy(&smeta, sc, 4);
        const uint8_t *sdata; uint32_t slen, sbytes;
        if ((smeta & FLAG_TWO_BYTE) == 0u && str_raw_view(vm, cage, sc, smeta, &sdata, &slen, &sbytes) && slen <= 4096u) {
            uint32_t s = 0u, e = slen;
            while (s < e) {
                uint8_t c = sdata[s];
                if (c == 0x20u || (c >= 0x09u && c <= 0x0Du) || c == 0xA0u) s++;
                else break;
            }
            while (e > s) {
                uint8_t c = sdata[e - 1u];
                if (c == 0x20u || (c >= 0x09u && c <= 0x0Du) || c == 0xA0u) e--;
                else break;
            }
            if (s == 0u && e == slen) {
                *out_res = slow_this;
                return 1;
            }
            uint32_t nlen = e - s;
            if (!vm->gc_stress && nlen <= 1024u) {
                if (nlen == 1u && sdata[s] < 128u && vm->ascii_chars[sdata[s]] != 0u) {
                    *out_res = PTAG_STRING | (uint64_t)vm->ascii_chars[sdata[s]];
                    return 1;
                }
                uint32_t sz = (16u + nlen + 7u) & ~7u;
                if (__builtin_expect(vm->nursery_ptr + sz <= vm->nursery_end, 1)) {
                    uint32_t off = vm->nursery_ptr;
                    vm->nursery_ptr = off + sz;
                    uint8_t *dst = cage + off;
                    uint64_t hdr0 = (uint64_t)CELL_STRING_INLINE | ((uint64_t)nlen << 32);
                    uint64_t hdr1 = (uint64_t)nlen << 32;
                    memcpy(dst, &hdr0, 8);
                    memcpy(dst + 8, &hdr1, 8);
                    if (nlen > 0u) memcpy(dst + 16, sdata + s, nlen);
                    *out_res = PTAG_STRING | (uint64_t)off;
                    return 1;
                }
            }
        }
    } break;
    case BID_REGEXP_EXEC:
    case BID_STRING_REPLACE:
        return native_regexp(vm, cage, bid, slow_this, slow_args, slow_argc, out_res);
    case BID_OBJECT_PROTO_TO_STRING: if (vm->obj_to_str[0] != 0u) {
        /* Object.prototype.toString C fast path */
        if (slow_this == ETAG_UNDEFINED) {
            *out_res = PTAG_STRING | (uint64_t)vm->obj_to_str[0];
            return 1;
        }
        if (slow_this == ETAG_NULL) {
            *out_res = PTAG_STRING | (uint64_t)vm->obj_to_str[1];
            return 1;
        }
        if (__builtin_expect(vm->to_string_tag_clean_epoch == vm->proto_epoch, 1)) {
            if (slow_this < FIRST_TAG_BITS) {
                *out_res = PTAG_STRING | (uint64_t)vm->obj_to_str[3];
                return 1;
            }
            if ((slow_this & PTAG_MASK) == PTAG_STRING) {
                *out_res = PTAG_STRING | (uint64_t)vm->obj_to_str[4];
                return 1;
            }
            if (slow_this == ETAG_TRUE || slow_this == ETAG_FALSE) {
                *out_res = PTAG_STRING | (uint64_t)vm->obj_to_str[2];
                return 1;
            }
            if ((slow_this & PTAG_MASK) == PTAG_OBJECT) {
                const uint8_t *o = cage + (uint32_t)slow_this;
                uint8_t k = o[0];
                if (k == CELL_ARRAY) {
                    uint32_t aproto, aprops;
                    memcpy(&aproto, o + 8, 4);
                    memcpy(&aprops, o + 16, 4);
                    if (aproto == vm->array_proto && aprops == 0u) {
                        *out_res = PTAG_STRING | (uint64_t)vm->obj_to_str[5];
                        return 1;
                    }
                } else if (k == CELL_CLOSURE || k == CELL_NATIVE_FN) {
                    uint32_t fproto, fprops;
                    memcpy(&fproto, o + 8, 4);
                    memcpy(&fprops, o + 16, 4);
                    if (fproto == vm->function_proto && fprops == 0u && inherits_function_proto(vm, o)) {
                        *out_res = PTAG_STRING | (uint64_t)vm->obj_to_str[6];
                        return 1;
                    }
                } else if (k == CELL_OBJECT && vm->obj_to_str[7] != 0u) {
                    uint32_t osh, opr; memcpy(&osh, o + 4, 4); memcpy(&opr, o + 12, 4);
                    if (opr == vm->object_proto || opr == 0u) {
                        const ByValEntry *be = inline_by_val_get_raw_4way(vm->by_val_get, osh, 0xfffffffeu);
                        if (be != NULL && (be->slot_kind >> 24) == PIC_ABSENT) {
                            *out_res = PTAG_STRING | (uint64_t)vm->obj_to_str[7];
                            return 1;
                        }
                    }
                }
            }
        }
    } break; case BID_OBJECT_GET_PROTO: if (slow_argc >= 1u && (slow_args[0] & PTAG_MASK) == PTAG_OBJECT) {
        /* Object.getPrototypeOf C fast path for ordinary objects and arrays */
        const uint8_t *o = cage + (uint32_t)slow_args[0];
        uint32_t ometa; memcpy(&ometa, o, 4);
        uint32_t okind = ometa & 0xffu;
        if (okind == CELL_OBJECT) {
            uint32_t pr; memcpy(&pr, o + 12, 4);
            *out_res = (pr == 0u) ? ETAG_NULL : (PTAG_OBJECT | (uint64_t)pr);
            return 1;
        } else if (okind == CELL_ARRAY || okind == CELL_NATIVE_FN
            || okind == CELL_MAP || okind == CELL_SET || okind == CELL_REGEXP || okind == CELL_PROMISE) {
            uint32_t pr; memcpy(&pr, o + 8, 4);
            *out_res = (pr == 0u) ? ETAG_NULL : (PTAG_OBJECT | (uint64_t)pr);
            return 1;
        }
    } break; case BID_OBJECT_FREEZE: {
        /* Object.freeze(x) C fast path for primitives and already-frozen non-Proxy cells */
        uint64_t v = (slow_argc >= 1u) ? slow_args[0] : ETAG_UNDEFINED;
        if ((v & PTAG_MASK) != PTAG_OBJECT) {
            *out_res = v;
            return 1;
        }
        uint32_t ometa; memcpy(&ometa, cage + (uint32_t)v, 4);
        if ((ometa & 0xffu) != CELL_PROXY && (ometa & FLAG_FROZEN) != 0u) {
            *out_res = v;
            return 1;
        }
    } break; case BID_OBJECT_IS_FROZEN: {
        /* Object.isFrozen(x) C fast path */
        uint64_t v = (slow_argc >= 1u) ? slow_args[0] : ETAG_UNDEFINED;
        if ((v & PTAG_MASK) != PTAG_OBJECT) { *out_res = ETAG_TRUE; return 1; }
        uint32_t om; memcpy(&om, cage + (uint32_t)v, 4);
        uint32_t ok = om & 0xffu;
        if (ok != CELL_PROXY) {
            if ((om & FLAG_FROZEN) != 0u) { *out_res = ETAG_TRUE; return 1; }
            if (ok == CELL_OBJECT && (om & FLAG_NON_EXTENSIBLE) == 0u) { *out_res = ETAG_FALSE; return 1; }
            if (ok == CELL_ARRAY && (om & FLAG_ARRAY_HAS_INDEX_PROPS) == 0u) {
                uint32_t ap; memcpy(&ap, cage + (uint32_t)v + 16, 4);
                if (ap == 0u) { *out_res = ETAG_FALSE; return 1; }
            }
        }
    } break; case BID_TYPED_ARRAY_FILL: if (slow_argc >= 1u && slow_argc <= 3u && slow_args[0] < FIRST_TAG_BITS) {
        if (slow_argc <= 2u && slow_args[0] == 0ull && ibex_try_ta_fill_zero_fast(vm, cage, slow_this, slow_args, slow_argc, out_res)) return 1;
        if (ibex_try_ta_fill_byte_fast(vm, cage, slow_this, slow_args, slow_argc, out_res)) return 1;
    } break; case BID_OBJECT_KEYS: if (slow_argc >= 1u) {
        if (ibex_try_call_builtin_extra(vm, cage, 11u, slow_args, slow_argc, out_res)) return 1;
    } break; case BID_OBJECT_IS: {
        /* Object.is(a, b) C fast path */
        uint64_t a = (slow_argc >= 1u) ? slow_args[0] : ETAG_UNDEFINED;
        uint64_t b = (slow_argc >= 2u) ? slow_args[1] : ETAG_UNDEFINED;
        if (inline_try_object_is(a, b, out_res)) return 1;
        if ((a & PTAG_MASK) == PTAG_STRING && (b & PTAG_MASK) == PTAG_STRING) {
            *out_res = inline_str_strict_eq(vm, cage, a, b) ? ETAG_TRUE : ETAG_FALSE;
            return 1;
        }
    } break; case BID_NUMBER_TO_STRING: if (slow_this < FIRST_TAG_BITS && !vm->gc_stress) {
        /* Number.prototype.toString(radix=10) C fast path for 32-bit integers */
        int ok_r10 = (slow_argc == 0u || slow_args[0] == ETAG_UNDEFINED);
        if (!ok_r10 && slow_args[0] < FIRST_TAG_BITS && u64_to_f64(slow_args[0]) == 10.0) ok_r10 = 1;
        if (ok_r10) {
            double d = u64_to_f64(slow_this);
            if (d >= -2147483648.0 && d <= 2147483647.0) {
                int32_t iv = (int32_t)d;
                if ((double)iv == d) {
                    if (iv >= 0 && iv <= 9 && vm->ascii_chars[(uint8_t)('0' + iv)] != 0u) {
                        *out_res = PTAG_STRING | (uint64_t)vm->ascii_chars[(uint8_t)('0' + iv)];
                        return 1;
                    }
                    char buf[12];
                    uint32_t pos = 12u;
                    uint32_t n = (iv < 0) ? (uint32_t)(-(int64_t)iv) : (uint32_t)iv;
                    do { buf[--pos] = (char)('0' + (n % 10u)); n /= 10u; } while (n != 0u);
                    if (iv < 0) buf[--pos] = '-';
                    uint32_t nlen = 12u - pos;
                    uint32_t sz = (16u + nlen + 7u) & ~7u;
                    if (__builtin_expect(vm->nursery_ptr + sz <= vm->nursery_end, 1)) {
                        uint32_t off = vm->nursery_ptr;
                        vm->nursery_ptr = off + sz;
                        uint8_t *dst = cage + off;
                        uint64_t hdr0 = (uint64_t)CELL_STRING_INLINE | ((uint64_t)nlen << 32);
                        uint64_t hdr1 = (uint64_t)nlen << 32;
                        memcpy(dst, &hdr0, 8);
                        memcpy(dst + 8, &hdr1, 8);
                        memcpy(dst + 16, buf + pos, nlen);
                        *out_res = PTAG_STRING | (uint64_t)off;
                        return 1;
                    }
                }
            }
#ifndef IBEX_JIT
            if (slow_argc <= 1u && ibex_try_string_ctor_f64_fast(vm, cage, slow_this, out_res)) {
                /* The VM allocator drops these too, so later concatenations allocate as before. */
                vm->concat_keys[0] = vm->concat_keys[1] = 0ull;
                return 1;
            }
#else
            if (slow_argc <= 1u && ibex_try_jit_decimal_fast(vm, cage, slow_this, out_res)) return 1;
#endif
        }
    } break; default: break; }
    return 0;
}

/* @ref LLP 0024#20-direct-regular-expression-calls-2026-12-19 — the property name at the call site chose this entry,
 * the live callee decides. A C hit records the completed scan before returning. */
extern int ibex_regexp_direct(VmState *vm, uint32_t bid, uint64_t receiver, const uint64_t *args, uint32_t unused, uint64_t *out);
int ibex_aot_call_regexp(VmState *vm, uint8_t *cage, uint64_t cv, uint64_t tv, const uint64_t *args, uint32_t argc, uint32_t unused, uint64_t *out) {
    if ((cv & PTAG_MASK) != PTAG_OBJECT || vm->fuel_remaining_u64 != UINT64_MAX) return 0;
    uint64_t head;
    uint32_t bound;
    memcpy(&head, cage + (uint32_t)cv, 8);
    uint32_t bid = (uint32_t)(head >> 32);
    if ((uint8_t)head != CELL_NATIVE_FN) return 0;
    memcpy(&bound, cage + (uint32_t)cv + OFF_NF_BOUND_CAP, 4);
    if (bound != 0u) return 0;
    if (argc != ((bid == BID_STRING_REPLACE) ? 2u : (bid == BID_REGEXP_EXEC || bid == BID_REGEXP_TEST) ? 1u : 0u)) return 0;
    if (bid == BID_REGEXP_TEST ? ibex_try_call_w16_fast(vm, cage, bid, tv, args, argc, out) : native_regexp(vm, cage, bid, tv, args, argc, out)) return 1;
    uint64_t two[2] = { args[0], argc == 2u ? args[1] : ETAG_UNDEFINED };
    return ibex_regexp_direct(vm, bid, tv, two, unused, out);
}

/* @ref LLP 0007.003#11-pre-spill-zero-safepoint-leaf-helper-ibex_try_call_native_or_cap_fast — pre-spill compact_ics native/cap/DataView leaf dispatch */
int ibex_try_call_native_or_cap_fast(
    VmState *vm,
    uint8_t *cage,
    uint64_t cv,
    uint64_t tv,
    const uint64_t *args,
    uint32_t argc,
    uint64_t *out_res
) {
    if (__builtin_expect((cv & PTAG_MASK) != PTAG_OBJECT || argc > 4u, 0)) return 0;
    const uint8_t *cl = cage + (uint32_t)cv;
    uint64_t cw0;
    memcpy(&cw0, cl, 8);
    if (__builtin_expect(((uint32_t)cw0 & 0xffu) != CELL_NATIVE_FN, 0)) return 0;
    uint32_t nbid = (uint32_t)(cw0 >> 32);
    /* Keep frequent collection operations out of the general native switch.
     * Function.call forwards its first argument as this only for the checked target. */
    if (nbid == BID_ARRAY_PUSH) return ibex_try_array_push_fast(vm, cage, tv, args, argc, out_res);
    if (nbid == BID_FUNCTION_CALL && argc == 2u && (tv & PTAG_MASK) == PTAG_OBJECT) {
        const uint8_t *fn = cage + (uint32_t)tv;
        if (*fn == CELL_NATIVE_FN && rd_u32(fn + OFF_HDR_EXTRA) == BID_OBJECT_PROTO_HAS_OWN
            && !rd_u32(fn + OFF_NF_BOUND_CAP))
            return ibex_try_has_own_fast(vm, cage, args[0], args + 1, (BID_OBJECT_PROTO_HAS_OWN << 16) | 1u, out_res);
    }
    if (nbid == BID_MAP_GET && argc == 1u)
        return ibex_try_coll_lookup_fast(vm, cage, tv, args, (BID_MAP_GET << 16) | 1u, out_res);
    if (nbid == BID_INVOKE_HOST_CAP) {
        return ibex_try_call_cap_fast(vm, cl, cw0, args, argc, out_res);
    }
    if (argc >= 1u && inline_unary_math(nbid, args[0], out_res)) return 1;
    if (nbid == BID_MATH_IMUL && argc >= 2u && args[0] < FIRST_TAG_BITS && args[1] < FIRST_TAG_BITS) {
        int32_t ia = js_to_i32(u64_to_f64(args[0])), ib = js_to_i32(u64_to_f64(args[1]));
        *out_res = f64_to_u64((double)(int32_t)((uint32_t)ia * (uint32_t)ib));
        return 1;
    }
    if (nbid == BID_MATH_CLZ32 && argc >= 1u && args[0] < FIRST_TAG_BITS) {
        uint32_t u = (uint32_t)js_to_i32(u64_to_f64(args[0]));
        *out_res = f64_to_u64((double)(u == 0u ? 32u : (uint32_t)__builtin_clz(u)));
        return 1;
    }
    if ((nbid == BID_STRING_INDEX_OF || nbid == BID_STRING_INCLUDES) && argc == 1u) {
        /* @ref LLP 0007.008#2-aot-inline-getbyval-cell_array--1-arg-stringprototypeindexofincludes — top-level 1-arg indexOf/includes */
        if (ibex_try_str_indexof_1(cage, nbid, tv, args[0], out_res)) return 1;
    }
    if ((nbid >= BID_DATAVIEW_GET_INT8 && nbid <= BID_DATAVIEW_GET_FLOAT64) || (nbid >= BID_DATAVIEW_SET_INT8 && nbid <= BID_DATAVIEW_SET_FLOAT64)) {
        return ibex_try_call_dataview_fast(vm, cage, nbid, tv, args, argc, out_res);
    }
    if (nbid != BID_INVOKE_EXTERNAL_NATIVE && argc <= 3u) {
        return ibex_try_call_native_fast(vm, cage, nbid, tv, args, argc, out_res);
    }
    return 0;
}
