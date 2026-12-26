/* Part of `lean.h`: lists in the loops of `lean_loops.rs`.
 *
 * @ref LLP 0024#2411-loops-over-plain-numbers — how long a loop may use what it knows of a list */

/* What a loop knows of a list. The type is LT_ASK until the loop needs it and after anything that can change it, or
 * LT_LATER after a call. Then only what reads the list looks at it: to learn what a write may do takes longer than one
 * write without knowing it. The elements of the types from LT_VIEW on are numbers in memory, in the order of the kinds
 * of a typed array. */
enum { LT_LATER, LT_ASK, LT_NONE, LT_VALUES, LT_TEXT, LT_WIDE, LT_ARRAY, LT_VIEW = 8, LT_BYTES = LT_VIEW, LT_WORDS = LT_VIEW + 5, LT_DOUBLES = LT_VIEW + 8 };
/* Whether an element takes any value in place, and which builtin methods the list has. With LT_LAZY the next write
 * asks for that. LT_HELD is a typed array whose place holds as long as its header does, with its kind above. */
enum { LT_LAZY = 1, LT_OPEN = 2, LT_PUSH = 4, LT_POP = 8, LT_CODES = 16, LT_HELD = 32, LT_KIND = 8 };
typedef struct { uint8_t *at; uint32_t n; uint16_t type, may; } LList;
/* Views can share their memory, but no other data is there. */
typedef struct { uint8_t v; } LByte;
typedef struct { uint16_t v; } __attribute__((may_alias)) LHalf;
typedef struct { uint32_t v; } __attribute__((may_alias)) LWord;
typedef struct { float v; } __attribute__((may_alias)) LFloat;
/* What the array `o` of `n` elements in `st` lets the loop do. `want` tells whether that reads the length, with LT_OPEN,
 * and which of the methods it calls. */
LN_IN uint32_t ln_rights(VmState *vm, uint8_t *cage, uint32_t o, uint64_t h, uint32_t st, uint32_t want) {
    uint32_t kind = (uint16_t)(h >> 16), may = LT_OPEN;
    if ((h & 0xff00u & ~(uint64_t)FLAG_REMEMBERED) || (kind != 0 && !ln_young(vm, st) && !(LH(st) & FLAG_REMEMBERED))) return 0;
    if (kind == 2u || LF(st + OFF_SVA_LEN) != (uint32_t)(h >> 32) || LH(st) >> 32 >= 1u << 28) return may;
    if ((want & LT_PUSH) && LN_STANDARD(o, LQ_push)) may |= LT_PUSH;
    if ((want & LT_POP) && LN_STANDARD(o, LQ_pop)) may |= LT_POP;
    return may;
}
LN_LEAF uint32_t ln_may(uint32_t o, uint32_t want) { LN_VM; return ln_rights(vm, cage, o, LH(o), LF(o + OFF_ARR_STORAGE), want); }
LN_LEAF_STORE LList ln_list(uint32_t o, uint32_t want) {
    LN_VM;
    LList l = { NULL, 0, LT_NONE, 0 };
    if (UNLIKELY(TAG(o) != 0)) {
        const uint8_t *data;
        uint32_t units, bytes, meta;
        if (TAG(o) == STAG_STRING && str_raw_view(vm, cage, cage + (o - STAG_STRING), (meta = (uint32_t)LH(o - STAG_STRING)), &data, &units, &bytes)) l = (LList){ (uint8_t *)data, units, meta & FLAG_TWO_BYTE ? LT_WIDE : LT_TEXT, ln_std[LQ_charCodeAt] != 1u ? LT_CODES : 0 };
        return l;
    }
    uint64_t h = LH(o);
    uint32_t n = (uint32_t)(h >> 32), kind = (uint16_t)(h >> 16);
    if (n > INT32_MAX) return l;
    if ((uint8_t)h == CELL_ARRAY) {
        uint32_t st = LF(o + OFF_ARR_STORAGE);
        l.n = n; l.type = LT_ARRAY;
        if (st == 0 || kind > 2u || LF(st + OFF_SVA_LEN) < n) return l;
        l.at = cage + st + OFF_SVA_SLOTS; l.type = kind == 0 ? LT_DOUBLES : LT_VALUES;
        l.may = ln_rights(vm, cage, o, h, st, want);
    } else if ((uint8_t)h == CELL_TYPED_ARRAY && kind <= 8u && !((want & LT_OPEN) && LF(o + OFF_TA_PROPS) != 0)) {
        uint8_t *p = n != 0 ? ln_view(vm, o, h, 0, &kind, 1) : NULL;
        if (n == 0 || p != NULL) l = (LList){ p, n, LT_VIEW + kind, LT_OPEN | LT_HELD | kind << LT_KIND };
    }
    return l;
}
#define LN_ASK(w, o, want) { LList l = ln_list(o, want); p##w = l.at; n##w = l.n; t##w = l.type; f##w = l.may; if (t##w <= LT_ASK) __builtin_unreachable(); }
/* The same for what reads a list, without a call when that is an array of values, which can have holes, or a short text.
 * The sum brings the first bit of both kinds of elements to the same place. */
#define LN_LOOK_TEXT(w, o, want) { \
    if (LIKELY(TAG(o) == STAG_STRING) && LIKELY((LH(o - STAG_STRING) & (0xffu | FLAG_TWO_BYTE)) == CELL_STRING_INLINE) && LIKELY(ln_std[LQ_charCodeAt] != 1u)) { \
        p##w = cage + (o - STAG_STRING) + OFF_STR_INLINE_DATA; n##w = (uint32_t)(LH(o - STAG_STRING) >> 32); t##w = LT_TEXT; f##w = LT_CODES; \
    } else LN_ASK(w, o, want) }
#define LN_LOOK(w, o, want) { uint32_t s; \
    if (LIKELY(TAG(o) == 0) && LIKELY((((uint32_t)LH(o) + (1u << 16)) & 0xfffe00ffu) == (CELL_ARRAY | (2u << 16))) && LIKELY((s = LF(o + OFF_ARR_STORAGE)) != 0) && LIKELY((n##w = (uint32_t)(LH(o) >> 32)) <= LF(s + OFF_SVA_LEN))) { \
        p##w = cage + s + OFF_SVA_SLOTS; f##w = t##w; t##w = LT_VALUES; \
    } else LN_LOOK_TEXT(w, o, want) }
/* Is the typed array in `o` still what the last look found? */
#define LN_HELD(w, o, want) (t##w == LT_LATER && (f##w & LT_HELD) && LH(o) == ((uint64_t)n##w << 32 | (f##w >> LT_KIND) << 16 | CELL_TYPED_ARRAY) && (!((want) & LT_OPEN) || LF(o + OFF_TA_PROPS) == 0))
/* The same for a read of a number, which is most likely in a typed array. */
#define LN_LOOK_VIEW(w, o, want) { if (LIKELY(LN_HELD(w, o, want))) t##w = LT_VIEW + (f##w >> LT_KIND); else LN_LOOK(w, o, want) }
/* The same for what is most likely a typed array of a known kind. */
#define LN_LOOK_AGAIN(w, o, want) { if (LIKELY(LN_HELD(w, o, want))) t##w = LT_VIEW + (f##w >> LT_KIND); else LN_ASK(w, o, want) }
/* The same for a write. */
#define LN_LOOK_OPEN(w, o, want) { if (LIKELY(LN_HELD(w, o, want))) t##w = LT_VIEW + (f##w >> LT_KIND); else if (t##w == LT_ASK) LN_ASK(w, o, want) }
/* Element `i` of the compact values, the units and the numbers at `p`. */
#define LN_ITEM(p, i) (((LField *)(p))[i].v)
#define LN_ITEM64(p, i) (((LWide *)(p))[i].v)
#define LN_WORD(p, i, type) ((type) == LT_WORDS ? (int64_t)(int32_t)((LWord *)(p))[i].v : (int64_t)((LWord *)(p))[i].v)
/* The integer that `d` is, or INT64_MIN. */
LN_IN int64_t ln_integer(double d) {
    int64_t n = d > -9007199254740992.0 && d < 9007199254740992.0 ? (int64_t)d : INT64_MIN;
    return (double)n == d && (n != 0 || f64_to_u64(d) == 0) ? n : INT64_MIN;
}
LN_IN int64_t ln_integer_of(const uint8_t *cage, uint32_t v) {
    double d;
    return TAG(v) == STAG_SMI ? (int32_t)v >> 3 : ln_f64(cage, v, &d) ? ln_integer(d) : INT64_MIN;
}
LN_LEAF int64_t ln_wide_integer(const uint8_t *cage, uint32_t v) { return ln_integer_of(cage, v); }
/* Element `i` of a list of `n` as a number, or ETAG_EMPTY. */
LN_LEAF uint64_t ln_item_number(const uint8_t *cage, const uint8_t *p, uint32_t n, uint32_t type, uint64_t i) {
    static const uint8_t shifts[] = { 0, 0, 0, 1, 1, 2, 2, 2, 3 };
    double d;
    if (i >= n) return ETAG_EMPTY;
    if (type >= LT_VIEW) return f64_to_u64(ln_view_double(p + (i << shifts[type - LT_VIEW]), type - LT_VIEW));
    return type == LT_VALUES && ln_f64(cage, LN_ITEM(p, i), &d) ? f64_to_u64(d) : ETAG_EMPTY;
}
/* The same as an integer, or INT64_MIN. */
LN_LEAF int64_t ln_item_integer(const uint8_t *cage, const uint8_t *p, uint32_t n, uint32_t type, uint64_t i) {
    static const uint8_t shifts[] = { 0, 0, 0, 1, 1, 2, 2 };
    if (i >= n) return INT64_MIN;
    if (type >= LT_VIEW + 7) return ln_integer(ln_view_double(p + (i << (type - (LT_VIEW + 5))), type - LT_VIEW));
    if (type >= LT_VIEW) return ln_view_int(p + (i << shifts[type - LT_VIEW]), type - LT_VIEW);
    return type == LT_VALUES ? ln_integer_of(cage, LN_ITEM(p, i)) : INT64_MIN;
}
/* The same as any value, or SV_EMPTY. */
LN_LEAF_STORE uint32_t ln_item_value(const uint8_t *p, uint32_t n, uint32_t type, uint64_t i) {
    LN_VM;
    if (i >= n) return SV_EMPTY;
    if (type == LT_VALUES) return LN_ITEM(p, i);
    if (type == LT_TEXT) return ln_unit_text(vm, p[i]);
    if (type == LT_BYTES) return SMI(p[i]);
    uint64_t w = type >= LT_VIEW ? ln_item_number(cage, p, n, type, i) : ETAG_EMPTY;
    return w < FIRST_TAG_BITS ? ln_small(vm, u64_to_f64(w)) : SV_EMPTY;
}
/* Append to the array `o` with the `n` elements at `p`, when it has room for one more. */
LN_IN int ln_item_next(uint8_t *cage, uint32_t o, uint8_t *p, uint32_t n) {
    if (UNLIKELY(n >= (uint32_t)(((LHead *)(p - OFF_SVA_SLOTS))->v >> 32))) return 0;
    LN_ITEM(p - OFF_SVA_SLOTS + OFF_SVA_LEN, 0) = n + 1u;
    LH(o) = (uint32_t)LH(o) | ((uint64_t)(n + 1u) << 32);
    return 1;
}
/* Take the last of its `n` elements away. */
LN_IN void ln_item_last(uint8_t *cage, uint32_t o, uint8_t *p, uint32_t n) {
    LN_ITEM(p - OFF_SVA_SLOTS + OFF_SVA_LEN, 0) = n - 1u;
    LH(o) = (uint32_t)LH(o) | ((uint64_t)(n - 1u) << 32);
}
#define LN_FITS(x) (sizeof(x) == 4 ? (uint32_t)(x) + (1u << 28) < (1u << 29) : (uint64_t)(x) + (1u << 28) < (1u << 29))
/* A copy of a loop waits longer each time that it gives up at once, `far` being the rounds that it has done. */
typedef struct { uint32_t wait, last; } LTry;
LN_LEAF_STORE void ln_gave_up(LTry *t, uint32_t far) { t->last = LN_STRESS || far >= 4u ? 0 : t->last >= 512u ? 1024u : t->last * 2u + 1u; t->wait = t->last; }
