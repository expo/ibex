/* Third part of `lean.h`: builtin methods that a call site runs without leaving the function.
 *
 * @ref LLP 0024#249-builtin-methods — a form belongs to a name and a number of arguments, and runs once a lookup of that
 * name on a receiver of that kind has found the builtin. `ln_std` then holds the prototype of the receiver, or its
 * shape, or the receiver itself for a function of one object such as `Array`. Any other value is no such builtin.
 * The forms call nothing, collect nothing and throw nothing. SV_EMPTY means that nothing has happened. */
#define LN_FORMS(X) \
    X(push, BID_ARRAY_PUSH, CELL_ARRAY) X(pop, BID_ARRAY_POP, CELL_ARRAY) X(at, BID_ARRAY_AT, CELL_ARRAY) X(join, BID_ARRAY_JOIN, CELL_ARRAY) \
    X(get, BID_MAP_GET, CELL_MAP) X(get_value, LN_NO_BID, CELL_SET) X(get_weak, BID_WEAKMAP_GET, CELL_WEAKMAP) \
    X(has, BID_MAP_HAS, CELL_MAP) X(has_value, BID_SET_HAS, CELL_SET) X(has_weak, BID_WEAKMAP_HAS, CELL_WEAKMAP) \
    X(set, BID_MAP_SET, CELL_MAP) X(set_value, LN_NO_BID, CELL_SET) X(set_weak, BID_WEAKMAP_SET, CELL_WEAKMAP) \
    X(add, LN_NO_BID, CELL_MAP) X(add_value, BID_SET_ADD, CELL_SET) X(add_weak, LN_NO_BID, CELL_WEAKMAP) \
    X(delete, BID_MAP_DELETE, CELL_MAP) X(delete_value, BID_SET_DELETE, CELL_SET) X(delete_weak, LN_NO_BID, CELL_WEAKMAP) \
    X(call, BID_FUNCTION_CALL, CELL_CLOSURE) X(apply, BID_FUNCTION_APPLY, CELL_CLOSURE) \
    X(charCodeAt, BID_STRING_CHAR_CODE_AT, CELL_STRING_INLINE) X(charAt, BID_STRING_CHAR_AT, CELL_STRING_INLINE) \
    X(slice, BID_STRING_SLICE, CELL_STRING_INLINE) X(slice_value, BID_ARRAY_SLICE, CELL_ARRAY) X(substring, BID_STRING_SUBSTRING, CELL_STRING_INLINE) \
    X(concat, LN_NO_BID, CELL_STRING_INLINE) X(concat_value, BID_ARRAY_CONCAT, CELL_ARRAY) \
    X(startsWith, BID_STRING_STARTS_WITH, CELL_STRING_INLINE) X(endsWith, BID_STRING_ENDS_WITH, CELL_STRING_INLINE) X(localeCompare, BID_STRING_LOCALE_COMPARE, CELL_STRING_INLINE) \
    X(includes, BID_STRING_INCLUDES, CELL_STRING_INLINE) X(includes_value, BID_ARRAY_INCLUDES, CELL_ARRAY) \
    X(indexOf, BID_STRING_INDEX_OF, CELL_STRING_INLINE) X(indexOf_value, BID_ARRAY_INDEX_OF, CELL_ARRAY) \
    X(test, BID_REGEXP_TEST, CELL_REGEXP) X(exec, BID_REGEXP_EXEC, CELL_REGEXP) \
    X(match, BID_STRING_MATCH, CELL_STRING_INLINE) X(search, BID_STRING_SEARCH, CELL_STRING_INLINE) X(replace, BID_STRING_REPLACE, CELL_STRING_INLINE) X(split, BID_STRING_SPLIT, CELL_STRING_INLINE) \
    X(isArray, BID_ARRAY_IS_ARRAY, 0) X(is, BID_OBJECT_IS, 0) X(keys, BID_OBJECT_KEYS, 0) X(hasOwn, BID_OBJECT_HAS_OWN, 0) X(fromCharCode, BID_STRING_FROM_CHAR_CODE, 0) \
    X(isInteger, BID_NUMBER_IS_INTEGER, 0) X(isSafeInteger, BID_NUMBER_IS_SAFE_INTEGER, 0) \
    X(imul, BID_MATH_IMUL, 0) X(clz32, BID_MATH_CLZ32, 0) X(floor, BID_MATH_FLOOR, 0) X(ceil, BID_MATH_CEIL, 0) \
    X(round, BID_MATH_ROUND, 0) X(trunc, BID_MATH_TRUNC, 0) X(max, BID_MATH_MAX, 0) X(min, BID_MATH_MIN, 0) \
    X(getInt8, BID_DATAVIEW_GET_INT8, CELL_OBJECT) X(getUint8, BID_DATAVIEW_GET_UINT8, CELL_OBJECT) \
    X(getInt16, BID_DATAVIEW_GET_INT16, CELL_OBJECT) X(getUint16, BID_DATAVIEW_GET_UINT16, CELL_OBJECT) \
    X(getInt32, BID_DATAVIEW_GET_INT32, CELL_OBJECT) X(getUint32, BID_DATAVIEW_GET_UINT32, CELL_OBJECT) \
    X(getFloat32, BID_DATAVIEW_GET_FLOAT32, CELL_OBJECT) X(getFloat64, BID_DATAVIEW_GET_FLOAT64, CELL_OBJECT) \
    X(setInt8, BID_DATAVIEW_SET_INT8, CELL_OBJECT) X(setUint8, BID_DATAVIEW_SET_UINT8, CELL_OBJECT) \
    X(setInt16, BID_DATAVIEW_SET_INT16, CELL_OBJECT) X(setUint16, BID_DATAVIEW_SET_UINT16, CELL_OBJECT) \
    X(setInt32, BID_DATAVIEW_SET_INT32, CELL_OBJECT) X(setUint32, BID_DATAVIEW_SET_UINT32, CELL_OBJECT) \
    X(setFloat32, BID_DATAVIEW_SET_FLOAT32, CELL_OBJECT) X(setFloat64, BID_DATAVIEW_SET_FLOAT64, CELL_OBJECT)
/* The collections have their forms in the order of their kinds, and no such method where this stands. */
#define LN_NO_BID 0xffffu
#define LN_FORM_ID(name, bid, kind) LQ_##name,
#define LN_FORM_ROW(name, bid, kind) { bid, kind },
enum { LN_FORMS(LN_FORM_ID) LN_STD };
static const struct { uint16_t bid, kind; } ln_forms[] = { LN_FORMS(LN_FORM_ROW) };
/* No prototype, shape or object is 1. `ln_fn` is the builtin itself. The last form is none. */
static uint32_t ln_std[LN_STD + 1] = { [0 ... LN_STD] = 1 }, ln_fn[LN_STD + 1] = { [0 ... LN_STD] = SV_EMPTY };
LN_NI void ln_forget_forms(void) { for (uint32_t k = 0; k < LN_STD; k++) { ln_std[k] = 1; ln_fn[k] = SV_EMPTY; } memset(ln_flat_shape, 0, sizeof ln_flat_shape); }

LN_IN int ln_kind(const uint8_t *cage, uint32_t o, uint32_t kind) { return LIKELY(TAG(o) == 0) && LIKELY((uint8_t)LH(o) == kind); }
/* Whether `cv` is the builtin `bid`. */
LN_IN int ln_is_native(const uint8_t *cage, uint32_t cv, uint32_t bid) {
    return LIKELY(TAG(cv) == 0) && LIKELY((LH(cv) & UINT64_C(0xffffffff000000ff)) == (((uint64_t)bid << 32) | CELL_NATIVE_FN));
}
/* What the C fast paths know about the regular expression `o`, unless it has properties of its own. */
LN_IN const RegExpFastEntry *ln_pattern(const VmState *vm, uint32_t o) {
    const uint8_t *cage = LN_CAGE;
    uint64_t h = LH(o);
    return LIKELY((h & (0xffu | FLAG_FROZEN)) == CELL_REGEXP) && LIKELY(LF(o + 8u) == vm->regexp_proto) && LIKELY(LF(o + 24u) == 0) && LIKELY(TAG(LF(o + 20u)) == STAG_SMI)
        && LIKELY(h >> 32 < vm->num_regexp_fast) ? &vm->regexp_fast[h >> 32] : NULL;
}
/* A lookup of the name `atom` behind the forms from `k` to `end` has found `cv` for `o`, or a getter gave it. */
LN_LEAF_STORE void ln_admit(uint32_t k, uint32_t end, uint32_t o, uint32_t cv, uint32_t atom) {
    LN_VM;
    if (ln_read(vm, o, ln_tag(ln_key(vm, o), atom)) != cv) return;
    for (; k < end; k++) {
        uint32_t kind = ln_forms[k].kind, std = 1;
        if (!ln_is_native(cage, cv, ln_forms[k].bid)) continue;
        if (ln_fn[k] == cv) return;
        if (kind == CELL_STRING_INLINE) std = TAG(o) == STAG_STRING ? 8u : 1u;
        else if (TAG(o) != 0) return;
        else if (kind == 0) {
            /* What a frozen object holds never changes. */
            uint32_t props = (uint8_t)LH(o) == CELL_NATIVE_FN ? LF(o + OFF_NF_PROPS) : o;
            if ((LH(o) & FLAG_FROZEN) && props != 0 && (LH(props) & FLAG_FROZEN)) std = o;
        } else if (kind == CELL_OBJECT) std = (uint8_t)LH(o) == kind ? (uint32_t)(LH(o) >> 32) : 1u;
        else if (kind == CELL_REGEXP) std = ln_pattern(vm, o) != NULL ? LF(o + 8u) : 1u;
        else if (((uint8_t)LH(o) == kind || (kind == CELL_CLOSURE && (uint8_t)LH(o) == CELL_NATIVE_FN)) && LF(o + 16u) == 0) std = LF(o + 8u);
        /* `push` must not meet a setter for an index. */
        if (std <= 1u || ln_young(vm, cv) || (kind != CELL_OBJECT && ln_young(vm, std)) || (k == LQ_push && !ln_clean(vm, o))) continue;
        if ((k == LQ_slice_value || k == LQ_concat_value) && !ln_species(vm)) continue;
        ln_std[k] = std; ln_fn[k] = cv;
    }
}

/* Arrays, functions and collections keep their prototype and their own properties at the same place. */
#define LN_STANDARD(o, k) (LIKELY(LF((o) + 8u) == ln_std[k]) && LIKELY(LF((o) + 16u) == 0))
/* The builtin behind the name of form `k` when `o` has that `kind`. */
LN_IN int ln_method_of(const uint8_t *cage, uint32_t o, uint32_t kind, uint32_t k) { return ln_kind(cage, o, kind) && LN_STANDARD(o, k); }
/* The same for a function of any kind. */
LN_IN int ln_fn_method(const uint8_t *cage, uint32_t o, uint32_t k) {
    return LIKELY(TAG(o) == 0) && (LIKELY((uint8_t)LH(o) == CELL_CLOSURE) || LIKELY((uint8_t)LH(o) == CELL_NATIVE_FN)) && LN_STANDARD(o, k);
}

/* The form for the collection `o` among those from `k` on. */
LN_IN uint32_t ln_form_of(const uint8_t *cage, uint32_t o, uint32_t k) {
    uint32_t kind = LIKELY(TAG(o) == 0) ? (uint32_t)(uint8_t)LH(o) - CELL_MAP : 3u;
    return LIKELY(kind < 3u) ? k + kind : LN_STD;
}
LN_IN uint32_t ln_coll_method(const uint8_t *cage, uint32_t o, uint32_t k) { return LIKELY((k = ln_form_of(cage, o, k)) != LN_STD) && LN_STANDARD(o, k) ? ln_fn[k] : SV_EMPTY; }

LN_IN uint32_t ln_push_in(VmState *vm, const uint8_t *cage, uint32_t o, uint32_t v) {
    return LN_STANDARD(o, LQ_push) ? ln_extend(vm, o, v) : SV_EMPTY;
}
LN_LEAF_STORE uint32_t lq_push(uint32_t o, uint32_t v) {
    LN_VM;
    return LN_STANDARD(o, LQ_push) ? ln_extend(vm, o, v) : SV_EMPTY;
}
LN_LEAF_STORE uint32_t ln_pop_far(uint32_t o) {
    LN_VM;
    uint64_t h = LH(o);
    uint32_t n = (uint32_t)(h >> 32), st = LF(o + OFF_ARR_STORAGE), v;
    if ((h & (UINT64_C(0xffff00ff) | FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY) return SV_EMPTY;
    if (n-- == 0) return SV_UNDEFINED;
    if (st == 0 || n + 1u != LF(st + OFF_SVA_LEN) || (v = ln_small(vm, u64_to_f64(LW(st + 16u + n * 8u)))) == SV_EMPTY) return SV_EMPTY;
    LF(st + OFF_SVA_LEN) = n;
    LH(o) = (uint32_t)h | ((uint64_t)n << 32);
    return v;
}
LN_LEAF_STORE uint32_t lq_pop(uint32_t o) {
    LN_VM;
    uint64_t h = LH(o);
    uint32_t n = (uint32_t)(h >> 32) - 1u, st = LF(o + OFF_ARR_STORAGE), v;
    if (UNLIKELY(!LN_STANDARD(o, LQ_pop))) return SV_EMPTY;
    if (UNLIKELY((h & (UINT64_C(0xffff00ff) | FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS)) != (CELL_ARRAY | (1u << 16)))) return ln_pop_far(o);
    if (h >> 32 == 0) return SV_UNDEFINED;
    if (UNLIKELY(st == 0) || UNLIKELY(n + 1u != LF(st + OFF_SVA_LEN)) || UNLIKELY((v = LF(st + OFF_SVA_SLOTS + n * 4u)) == SV_EMPTY)) return SV_EMPTY;
    LF(st + OFF_SVA_SLOTS + n * 4u) = SV_EMPTY;
    LF(st + OFF_SVA_LEN) = n;
    LH(o) = h - (UINT64_C(1) << 32);
    return v;
}
/* An array counts a negative position from its end. */
LN_LEAF_STORE uint32_t lq_nth(uint32_t o, uint32_t k) {
    LN_VM;
    uint32_t n = (uint32_t)(LH(o) >> 32), v;
    if (UNLIKELY(!LN_STANDARD(o, LQ_at)) || UNLIKELY(TAG(k) != STAG_SMI) || UNLIKELY(n >= 1u << 28)) return SV_EMPTY;
    if ((int32_t)k < 0) k += n << 3;
    if (k >> 3 >= n) return SV_UNDEFINED;
    return LIKELY((v = ln_at(cage, o, k)) != SV_EMPTY) ? v : ln_at_index(o, k);
}
LN_IN uint32_t ln_is_array(const VmState *vm, uint32_t v) {
    const uint8_t *cage = LN_CAGE;
    if (UNLIKELY(TAG(v) != 0)) return SV_FALSE;
    return LIKELY((uint8_t)LH(v) == CELL_ARRAY) ? SV_TRUE : UNLIKELY((uint8_t)LH(v) == CELL_PROXY) || UNLIKELY(v == vm->array_proto) ? SV_EMPTY : SV_FALSE;
}

/* What the table of a collection holds in the place of a deleted entry. */
#define LN_TAKEN_OUT 0xfffffffcu
/* The hash of the text in a string, which most strings hold after their first lookup. */
LN_LEAF_STORE uint32_t ln_hash(uint32_t s) {
    LN_VM;
    const uint8_t *data;
    uint32_t hash = 0x811c9dc5u, units, bytes;
    if ((LH(s) & FLAG_TWO_BYTE) || !str_raw_view(vm, cage, cage + s, (uint32_t)LH(s), &data, &units, &bytes) || units > 1024u) return 0;
    for (uint32_t i = 0; i < units; i++) hash = (hash ^ data[i]) * 0x01000193u;
    if ((LH(s) & (0xffu | FLAG_COW)) == CELL_STRING_INLINE && ln_young(vm, s)) LF(s + OFF_STR_INLINE_HASH) = hash;
    return hash;
}
/* The hash of an object or a small number. */
LN_IN uint32_t ln_mixed(uint32_t key) {
    uint64_t bits = TAG(key) == 0 ? key >> 3 : f64_to_u64((double)((int32_t)key >> 3));
    uint32_t hash = (uint32_t)(bits ^ (bits >> 32));
    hash ^= hash >> 16; hash *= 0x7feb352du; hash ^= hash >> 15; hash *= 0x846ca68bu;
    return hash ^ hash >> 16;
}
/* The position of `key` among the entries of a collection: -1 is none, -2 when this does not tell. `spot` is the place
 * in the table that leads there, or the one for a new entry. */
LN_IN int32_t ln_entry_far(VmState *vm, uint32_t o, uint32_t key, uint32_t *spot) {
    const uint8_t *cage = LN_CAGE;
    uint64_t h = LH(o);
    uint32_t ent = LF(o + OFF_COLL_ENTRIES), table = LF(o + OFF_COLL_HT), pad = LF(o + OFF_COLL_PAD), step = (uint8_t)h == CELL_SET ? 1u : 2u, hash, len;
    if (UNLIKELY((uint32_t)h >> 16 != 0)) return -2;
    if (spot == NULL && h >> 32 == 0) return -1;
    if (UNLIKELY(pad != 0 && pad != vm->obj_hash_epoch) || UNLIKELY(ent == 0) || UNLIKELY((len = LF(ent + OFF_SVA_LEN)) > LH(ent) >> 32)) return -2;
    /* Those hold nothing but objects and symbols. */
    if ((uint8_t)h == CELL_WEAKMAP && TAG(key) != 0) return spot == NULL && TAG(key) != STAG_SYM_OR_CAP ? -1 : -2;
    int text = TAG(key) == STAG_STRING;
    if (text) {
        if (UNLIKELY((hash = LF(key - STAG_STRING + 8u)) == 0) && (hash = ln_hash(key - STAG_STRING)) == 0) return -2;
        if (UNLIKELY(LH(key - STAG_STRING) & FLAG_TWO_BYTE)) return -2;
    } else if (TAG(key) == 0) hash = ln_mixed(key);
    else if (TAG(key) == STAG_SMI) {
        uint32_t at = (key >> 3) * step;
        if (spot == NULL && (int32_t)key >= 0 && at + step <= len && LF(ent + OFF_SVA_SLOTS + at * 4u) == key) return (int32_t)at;
        hash = ln_mixed(key);
    } else return -2;
    uint32_t room = table != 0 ? LF(table + OFF_SVA_LEN) : len / step, mask = table != 0 ? room - 1u : UINT32_MAX;
    if (table != 0 ? UNLIKELY(room == 0 || (room & mask) != 0 || room > LH(table) >> 32) : UNLIKELY(len > 32u)) return -2;
    uint32_t free = UINT32_MAX;
    for (uint32_t i = 0, at = table != 0 ? hash & mask : 0; i < room; i++, at = (at + 1u) & mask) {
        uint32_t slot = at * step;
        if (table != 0) {
            uint32_t b = LF(table + OFF_SVA_SLOTS + at * 4u);
            if (b == SV_EMPTY || b == LN_TAKEN_OUT) {
                if (free == UINT32_MAX) free = at;
                if (b == SV_EMPTY) break;
                continue;
            }
            slot = b >> 3;
        }
        if (UNLIKELY(slot + step > len)) return -2;
        uint32_t k = LF(ent + OFF_SVA_SLOTS + slot * 4u);
        int same = k == key;
        if (!same && text && TAG(k) == STAG_STRING) {
            uint32_t other = LF(k - STAG_STRING + 8u);
            if (UNLIKELY(LH(k - STAG_STRING) & FLAG_TWO_BYTE)) return -2;
            same = (other == 0 || other == hash) && LH(k - STAG_STRING) >> 32 == LH(key - STAG_STRING) >> 32 && ln_same_text(k, key);
        } else if (TAG(key) == STAG_SMI && UNLIKELY(TAG(k) == STAG_BOXED_DOUBLE)) return -2;
        if (same) { if (spot != NULL) *spot = at; return (int32_t)slot; }
    }
    if (spot != NULL) *spot = free;
    return -1;
}
/* The same for a string that holds its hash, an object or a small number, when a table leads to it or to nothing, and
 * for all of them among a few entries without a table. */
LN_IN int32_t ln_entry_at(const VmState *vm, uint32_t o, uint32_t key) {
    const uint8_t *cage = LN_CAGE;
    uint32_t ent = LF(o + OFF_COLL_ENTRIES), table = LF(o + OFF_COLL_HT), hash;
    if (table == 0) {
        uint32_t step = (uint8_t)LH(o) == CELL_SET ? 4u : 8u, same;
        if (LH(o) >> 32 == 0) return -1;
        const uint8_t *from = cage + ent + OFF_SVA_SLOTS, *end = from + LF(ent + OFF_SVA_LEN) * 4u;
        if (LIKELY(TAG(key) == STAG_STRING)) {
            for (const uint8_t *at = from; at < end; at += step) {
                uint32_t k = LN_AT(at, 0);
                if (k != key && (TAG(k) != STAG_STRING || LIKELY(LH(k - STAG_STRING) >> 32 != LH(key - STAG_STRING) >> 32))) continue;
                if (k == key || (same = ln_alike(cage, k - STAG_STRING, key - STAG_STRING)) == 1u) return (int32_t)((at - from) >> 2);
                if (same == 2u) return -2;
            }
            return -1;
        }
        if (TAG(key) != 0 && TAG(key) != STAG_SMI) return -2;
        for (const uint8_t *at = from; at < end; at += step) {
            if (LN_AT(at, 0) == key) return (int32_t)((at - from) >> 2);
            if (UNLIKELY(TAG(LN_AT(at, 0)) == STAG_BOXED_DOUBLE)) return -2;
        }
        return -1;
    }
    if (UNLIKELY(LF(o + OFF_COLL_PAD) != 0 && LF(o + OFF_COLL_PAD) != vm->obj_hash_epoch)) return -2;
    if (LIKELY(TAG(key) == STAG_STRING)) {
        hash = LF(key - STAG_STRING + 8u);
        if (UNLIKELY(hash == 0) || UNLIKELY(LH(key - STAG_STRING) & FLAG_TWO_BYTE)) return -2;
    } else if (TAG(key) == STAG_SMI) {
        /* Numbers from 0 on often came in this order. */
        uint32_t at = (uint8_t)LH(o) == CELL_SET ? key >> 3 : (key >> 3) * 2u;
        if (at < LF(ent + OFF_SVA_LEN) && LF(ent + OFF_SVA_SLOTS + at * 4u) == key) return (int32_t)at;
        hash = ln_mixed(key);
    } else if (TAG(key) == 0) hash = ln_mixed(key);
    else return -2;
    uint32_t mask = LF(table + OFF_SVA_LEN) - 1u;
    for (uint32_t at = hash;; at++) {
        uint32_t b = LF(table + OFF_SVA_SLOTS + (at & mask) * 4u), k;
        if (b == SV_EMPTY) return -1;
        if (UNLIKELY(b == LN_TAKEN_OUT)) return -2;
        k = LF(ent + OFF_SVA_SLOTS + (b >> 3) * 4u);
        if (LIKELY(k == key)) return (int32_t)(b >> 3);
        if (UNLIKELY(TAG(k) == STAG_BOXED_DOUBLE)) return -2;
        if (TAG(k) != STAG_STRING || TAG(key) != STAG_STRING || LH(k - STAG_STRING) >> 32 != LH(key - STAG_STRING) >> 32) continue;
        /* The same text can come from another cell. One of two-byte units holds another hash than the table uses. */
        if (LF(k - STAG_STRING + 8u) != hash && LF(k - STAG_STRING + 8u) != 0 && LIKELY(!(LH(k - STAG_STRING) & FLAG_TWO_BYTE))) continue;
        uint32_t same = ln_alike(cage, k - STAG_STRING, key - STAG_STRING);
        if (same != 0) return same == 1u ? (int32_t)(b >> 3) : -2;
    }
}
/* The first place of the table for such a string: -3 when that does not settle it. */
LN_IN int32_t ln_entry_first(const uint8_t *cage, uint32_t o, uint32_t key) {
    uint32_t table = LF(o + OFF_COLL_HT), hash, b;
    if (UNLIKELY(TAG(key) != STAG_STRING) || UNLIKELY(table == 0) || UNLIKELY(LF(o + OFF_COLL_PAD) != 0)) return -3;
    if (UNLIKELY((hash = LF(key - STAG_STRING + 8u)) == 0) || UNLIKELY(LH(key - STAG_STRING) & FLAG_TWO_BYTE)) return -3;
    b = LF(table + OFF_SVA_SLOTS + (hash & (LF(table + OFF_SVA_LEN) - 1u)) * 4u);
    if (b == SV_EMPTY) return -1;
    return LIKELY(b != LN_TAKEN_OUT) && LIKELY(LF(LF(o + OFF_COLL_ENTRIES) + OFF_SVA_SLOTS + (b >> 3) * 4u) == key) ? (int32_t)(b >> 3) : -3;
}
LN_IN uint32_t ln_got(const uint8_t *cage, uint32_t o, int32_t at) {
    return LIKELY(at >= 0) ? LF(LF(o + OFF_COLL_ENTRIES) + OFF_SVA_SLOTS + (uint32_t)at * 4u + 4u) : at == -1 ? SV_UNDEFINED : SV_EMPTY;
}
LN_LEAF_STORE uint32_t ln_get_far(uint32_t o, uint32_t key) { LN_VM; return ln_got(cage, o, ln_entry_far(vm, o, key, NULL)); }
LN_LEAF_STORE uint32_t lq_get(uint32_t o, uint32_t key) {
    LN_VM;
    if (UNLIKELY(!LN_STANDARD(o, ln_form_of(cage, o, LQ_get)))) return SV_EMPTY;
    int32_t at = ln_entry_first(cage, o, key);
    if (LIKELY(at != -3)) return ln_got(cage, o, at);
    at = ln_entry_at(vm, o, key);
    return LIKELY(at != -2) ? ln_got(cage, o, at) : ln_get_far(o, key);
}
LN_LEAF_STORE uint32_t ln_has_far(uint32_t o, uint32_t key) {
    LN_VM;
    int32_t at = ln_entry_far(vm, o, key, NULL);
    return at >= 0 ? SV_TRUE : at == -1 ? SV_FALSE : SV_EMPTY;
}
LN_LEAF_STORE uint32_t lq_has(uint32_t o, uint32_t key) {
    LN_VM;
    if (UNLIKELY(!LN_STANDARD(o, ln_form_of(cage, o, LQ_has)))) return SV_EMPTY;
    int32_t at = ln_entry_first(cage, o, key);
    if (LIKELY(at != -3)) return SVB(at >= 0);
    at = ln_entry_at(vm, o, key);
    return LIKELY(at != -2) ? SVB(at >= 0) : ln_has_far(o, key);
}
/* `o.set(key, v)` or `o.add(key)` while there is room, by the rules of `ibex_try_call_coll_fast`. */
LN_LEAF_STORE uint32_t lq_insert(uint32_t o, uint32_t key, uint32_t v, uint32_t form) {
    LN_VM;
    if (UNLIKELY(!LN_STANDARD(o, ln_form_of(cage, o, form)))) return SV_EMPTY;
    uint32_t spot, weak = (uint8_t)LH(o) == CELL_WEAKMAP, step = (uint8_t)LH(o) == CELL_SET ? 1u : 2u;
    int32_t at = ln_entry_far(vm, o, key, &spot);
    if (at == -2) return SV_EMPTY;
    uint32_t ent = LF(o + OFF_COLL_ENTRIES), table = LF(o + OFF_COLL_HT), n = LF(ent + OFF_SVA_LEN), live = (uint32_t)(LH(o) >> 32);
    if (!ln_takes(vm, ent, LH(ent), key) || !ln_takes(vm, ent, LH(ent), v) || (weak && (!ln_takes(vm, o, LH(o), key) || !ln_takes(vm, o, LH(o), v)))) return SV_EMPTY;
    if (at < 0) {
        at = (int32_t)n;
        if (n + step > LH(ent) >> 32 || (table != 0 ? spot == UINT32_MAX || (LF(table + 12u) + 1u) * 4u >= LF(table + OFF_SVA_LEN) * 3u : live > 2u)) return SV_EMPTY;
        if (table != 0) {
            LF(table + 12u) += LF(table + OFF_SVA_SLOTS + spot * 4u) == SV_EMPTY;
            LF(table + OFF_SVA_SLOTS + spot * 4u) = SMI(n);
            /* The hash of an object is its address. */
            if (TAG(key) == 0) { LF(o + OFF_COLL_PAD) = vm->obj_hash_epoch; if (ln_young(vm, key)) vm->nursery_epoch_refs = 1u; }
        }
        LF(ent + OFF_SVA_SLOTS + n * 4u) = key;
        LF(ent + OFF_SVA_LEN) = n + step;
        LH(o) += UINT64_C(1) << 32;
    }
    if (step == 2u) LF(ent + OFF_SVA_SLOTS + (uint32_t)at * 4u + 4u) = v;
    return o;
}
LN_LEAF_STORE uint32_t lq_delete(uint32_t o, uint32_t key) {
    LN_VM;
    uint32_t spot;
    if (UNLIKELY(!LN_STANDARD(o, ln_form_of(cage, o, LQ_delete)))) return SV_EMPTY;
    if (LH(o) >> 32 == 0) return SV_FALSE;
    int32_t at = ln_entry_far(vm, o, key, &spot);
    if (at < 0) return at == -1 ? SV_FALSE : SV_EMPTY;
    uint32_t ent = LF(o + OFF_COLL_ENTRIES), table = LF(o + OFF_COLL_HT);
    if (table != 0) LF(table + OFF_SVA_SLOTS + spot * 4u) = LN_TAKEN_OUT;
    LF(ent + OFF_SVA_SLOTS + (uint32_t)at * 4u) = SV_EMPTY;
    if ((uint8_t)LH(o) == CELL_MAP) LF(ent + OFF_SVA_SLOTS + (uint32_t)at * 4u + 4u) = SV_EMPTY;
    LH(o) -= UINT64_C(1) << 32;
    return SV_TRUE;
}

/* Whether `o` has the property `k` itself. */
LN_BY_NAME(lq_own, LN_HAS_OWN, SV_EMPTY)
/* The compiled function behind `o`, when its method of form `k` is the builtin. */
LN_IN LFn ln_through(const VmState *vm, uint32_t o, uint32_t k) {
    const uint8_t *cage = LN_CAGE;
    return ln_kind(cage, o, CELL_CLOSURE) && LN_STANDARD(o, k) && LIKELY(LF(o + OFF_CL_MOD_ID) == vm->cur_module_id) ? ln_quick[LH(o) >> 32] : NULL;
}
/* Is this `hasOwnProperty`, with the usual `call`? */
LN_IN int ln_tests_own(const uint8_t *cage, uint32_t f) { return ln_is_native(cage, f, BID_OBJECT_PROTO_HAS_OWN) && LN_STANDARD(f, LQ_call); }

/* The text of a string with one-byte units. */
LN_IN int ln_text(const VmState *vm, uint32_t s, const uint8_t **data, uint32_t *n) {
    const uint8_t *cage = LN_CAGE;
    uint32_t bytes;
    if (UNLIKELY(TAG(s) != STAG_STRING)) return 0;
    s -= STAG_STRING;
    return LIKELY(!(LH(s) & FLAG_TWO_BYTE)) && LIKELY(str_raw_view(vm, cage, cage + s, (uint32_t)LH(s), data, n, &bytes));
}
LN_LEAF_STORE uint32_t lq_charCodeAt(uint32_t s, uint32_t k) {
    LN_VM;
    const uint8_t *data;
    uint32_t units, bytes, wide = (LH(s - STAG_STRING) & FLAG_TWO_BYTE) != 0;
    if (UNLIKELY(ln_std[LQ_charCodeAt] == 1u) || UNLIKELY((k & 0x80000007u) != STAG_SMI) || UNLIKELY(!str_raw_view(vm, cage, cage + (s - STAG_STRING), (uint32_t)LH(s - STAG_STRING), &data, &units, &bytes))) return SV_EMPTY;
    if (UNLIKELY(k >> 3 >= units)) return SV_EMPTY;
    return SMI(wide ? rd_u16(data + (k >> 3) * 2u) : data[k >> 3]);
}
LN_IN uint32_t ln_code_at(const VmState *vm, const uint8_t *cage, uint32_t s, uint32_t k) {
    if (UNLIKELY(TAG(s) != STAG_STRING) || UNLIKELY(ln_std[LQ_charCodeAt] == 1u) || UNLIKELY((k & 0x80000007u) != STAG_SMI)) return SV_EMPTY;
    uint32_t sp = s - STAG_STRING, i = k >> 3;
    uint64_t h = LH(sp);
    if (UNLIKELY(i >= h >> 32)) return SV_EMPTY;
    if (LIKELY((h & (0xffu | FLAG_TWO_BYTE)) == CELL_STRING_INLINE)) return SMI(cage[sp + OFF_STR_INLINE_DATA + i]);
    if (LIKELY((h & (0xffu | FLAG_TWO_BYTE)) == CELL_STRING_EXT)) {
        uint8_t *ep; uint32_t elen, cbytes = LF(sp + OFF_STR_EXT_BYTE_LEN);
        if (LIKELY(ept_resolve(vm, LF(sp + OFF_STR_EXT_EPT), EPT_KIND_STRING, &ep, &elen)) && LIKELY(cbytes <= elen) && LIKELY(i < cbytes)) return SMI(ep[i]);
    }
    return SV_EMPTY;
}
/* One unit as a string. */
LN_IN uint32_t ln_unit_text(const VmState *vm, uint32_t c) { return c < 128u && vm->ascii_chars[c] != 0 ? vm->ascii_chars[c] | STAG_STRING : SV_EMPTY; }
/* Copy up to 64 bytes to a place with room for as many. */
LN_IN void ln_copy_short(uint8_t *dst, const uint8_t *src, uint32_t n) {
    if (n >= 16u) {
        memcpy(dst, src, 16); memcpy(dst + n - 16u, src + n - 16u, 16);
        if (n > 32u) { memcpy(dst + 16, src + 16, 16); memcpy(dst + n - 32u, src + n - 32u, 16); }
    } else if (LIKELY(((uintptr_t)src & 4095u) <= 4080u)) memcpy(dst, src, 16); /* A page is there as a whole. */
    else ibex_append_bytes(dst, src, n);
}
/* `n` one-byte units of `s`, which start at `src`, as another string: a copy, or a part of the same text. */
LN_IN uint32_t ln_new_text(VmState *vm, uint32_t s, const uint8_t *src, uint32_t from, uint32_t n) {
    uint8_t *cage = LN_CAGE;
    uint32_t p, inner = (uint8_t)LH(s - STAG_STRING) == CELL_STRING_SLICE;
    if (UNLIKELY(vm->nursery_end - vm->nursery_ptr < 96u) || (p = ln_bump(vm, n > 64u ? 24u : (OFF_STR_INLINE_DATA + n + 7u) & ~7u)) == 0) return SV_EMPTY;
    if (n > 64u) {
        LH(p) = CELL_STRING_SLICE | ((uint64_t)n << 32);
        LW(p + 8u) = (uint64_t)((inner ? LF(s - STAG_STRING + OFF_STR_SLICE_BYTE_OFF) : 0) + from) << 32;
        LW(p + 16u) = n | (uint64_t)(inner ? LF(s - STAG_STRING + OFF_STR_SLICE_PARENT) : s - STAG_STRING) << 32;
        return p | STAG_STRING;
    }
    LH(p) = CELL_STRING_INLINE | ((uint64_t)n << 32); LW(p + 8u) = (uint64_t)n << 32;
    ln_copy_short(cage + p + OFF_STR_INLINE_DATA, src, n);
    return p | STAG_STRING;
}
LN_LEAF_STORE uint32_t lq_charAt(uint32_t s, uint32_t k) {
    LN_VM;
    const uint8_t *data;
    uint32_t n;
    if (UNLIKELY(ln_std[LQ_charAt] == 1u) || (k & 0x80000007u) != STAG_SMI || !ln_text(vm, s, &data, &n) || k >> 3 >= n) return SV_EMPTY;
    return ln_unit_text(vm, data[k >> 3]);
}
/* Positions from the start of `n` elements. A negative one can count from their end. */
LN_IN void ln_clamp(int32_t *from, int32_t *to, int32_t n, int signs) {
    if (signs && *from < 0) *from += n;
    if (signs && *to < 0) *to += n;
    *from = *from < 0 ? 0 : *from > n ? n : *from;
    *to = *to < 0 ? 0 : *to > n ? n : *to;
}
/* From `a` to `b`, which are positions in the text or behind it. */
LN_IN uint32_t ln_part_of(VmState *vm, uint32_t s, uint32_t form, uint32_t a, uint32_t b) {
    const uint8_t *data;
    uint32_t n;
    int32_t from = (int32_t)a >> 3, to;
    if (UNLIKELY(ln_std[form] == 1u) || TAG(a) != STAG_SMI || (TAG(b) != STAG_SMI && b != SV_UNDEFINED) || !ln_text(vm, s, &data, &n)) return SV_EMPTY;
    to = b == SV_UNDEFINED ? (int32_t)n : (int32_t)b >> 3;
    ln_clamp(&from, &to, (int32_t)n, form == LQ_slice);
    if (form == LQ_substring && from > to) { int32_t t = from; from = to; to = t; }
    if (from == 0 && to == (int32_t)n) return s;
    if (from >= to) return vm->empty_str != 0 ? vm->empty_str | STAG_STRING : SV_EMPTY;
    return to - from == 1 && data[from] < 128u ? ln_unit_text(vm, data[from]) : ln_new_text(vm, s, data + from, (uint32_t)from, (uint32_t)(to - from));
}
/* `ibex_try_array_slice_fast` for more elements and all kinds of them. */
LN_LEAF_STORE uint32_t lq_slice_value(uint32_t o, uint32_t a, uint32_t b) {
    LN_VM;
    uint64_t h = LH(o);
    uint32_t st = LF(o + OFF_ARR_STORAGE), kind = (uint16_t)(h >> 16), n, cap, p;
    int32_t from = a == SV_UNDEFINED ? 0 : (int32_t)a >> 3, to = b == SV_UNDEFINED ? (int32_t)(h >> 32) : (int32_t)b >> 3;
    if (!LN_STANDARD(o, LQ_slice_value) || (h & (0xffu | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY || (int64_t)h < 0
        || (a != SV_UNDEFINED && TAG(a) != STAG_SMI) || (b != SV_UNDEFINED && TAG(b) != STAG_SMI)) return SV_EMPTY;
    ln_clamp(&from, &to, (int32_t)(h >> 32), 1);
    if (from >= to) return lq_new_array(4u);
    n = (uint32_t)(to - from); cap = LN_ARRAY_CAP(n);
    if (n > 1023u || st == 0 || kind > 2u || (uint32_t)to > LF(st + OFF_SVA_LEN)) return SV_EMPTY;
    if (kind == 2u) for (int32_t i = from; i < to; i++) if (LF(st + OFF_SVA_SLOTS + (uint32_t)i * 4u) == SV_EMPTY) return SV_EMPTY;
    if ((p = ln_bump(vm, LN_ARRAY_SIZE(kind == 0 ? n * 2u : cap))) == 0) return SV_EMPTY;
    if (kind != 0) return ln_make_array(vm, p, (const uint32_t *)(const void *)(cage + st + OFF_SVA_SLOTS) + from, n, cap);
    LH(p) = CELL_DOUBLE_ARRAY | ((uint64_t)n << 32); LW(p + OFF_SVA_LEN) = n;
    ln_copy_values(cage + p + OFF_SVA_SLOTS, cage + st + OFF_SVA_SLOTS + (uint32_t)from * 8u, n * 2u);
    return ln_array_cell(vm, p + 16u + n * 8u, p, n, 0);
}
/* Whether `o` is an array that nothing can observe a copy of. With `packed` it must have no holes either. */
LN_IN uint32_t ln_plain_array(const VmState *vm, uint32_t o, uint32_t packed) {
    const uint8_t *cage = LN_CAGE;
    if (!ln_kind(cage, o, CELL_ARRAY) || LF(o + OFF_ARR_PROTO) != vm->array_proto || LF(o + OFF_ARR_PROPS) != 0 || (packed == SV_TRUE && (uint32_t)LH(o) >> 16 > 1u)) return SV_FALSE;
    return LIKELY(vm->fast_array_valid_epoch == vm->proto_epoch) ? SV_TRUE : SV_EMPTY;
}
/* `o.concat(v)` of packed arrays, or with one value that is no object. */
LN_LEAF_STORE uint32_t lq_concat(uint32_t o, uint32_t v) {
    LN_VM;
    if (TAG(o) != 0 || !LN_STANDARD(o, LQ_concat_value) || ln_plain_array(vm, o, SV_TRUE) != SV_TRUE) return SV_EMPTY;
    uint32_t one = TAG(v) != 0, n = (uint32_t)(LH(o) >> 32), m = one ? 1u : (uint32_t)(LH(v) >> 32), st = LF(o + OFF_ARR_STORAGE), other = one ? 0 : LF(v + OFF_ARR_STORAGE), p;
    if ((!one && ln_plain_array(vm, v, SV_TRUE) != SV_TRUE) || n + m > 1023u || !ln_clean(vm, o)) return SV_EMPTY;
    if (n != 0 && ((uint32_t)LH(o) >> 16 != 1u || st == 0 || n > LF(st + OFF_SVA_LEN))) return SV_EMPTY;
    if (!one && m != 0 && ((uint32_t)LH(v) >> 16 != 1u || other == 0 || m > LF(other + OFF_SVA_LEN))) return SV_EMPTY;
    if (n + m == 0) return lq_new_array(4u);
    if ((p = ln_bump(vm, LN_ARRAY_SIZE(LN_ARRAY_CAP(n + m)))) == 0) return SV_EMPTY;
    uint32_t out = ln_make_array(vm, p, (const uint32_t *)(const void *)(cage + st + OFF_SVA_SLOTS), n, LN_ARRAY_CAP(n + m));
    if (one) LF(p + OFF_SVA_SLOTS + n * 4u) = v;
    else ln_copy_values(cage + p + OFF_SVA_SLOTS + n * 4u, cage + other + OFF_SVA_SLOTS, m);
    LF(p + OFF_SVA_LEN) = n + m;
    LH(out) = CELL_ARRAY | (1u << 16) | ((uint64_t)(n + m) << 32);
    return out;
}
LN_LEAF_STORE uint32_t lq_slice(uint32_t s, uint32_t a, uint32_t b) { LN_VM; return TAG(s) == 0 ? lq_slice_value(s, a, b) : ln_part_of(vm, s, LQ_slice, a, b); }
LN_LEAF_STORE uint32_t lq_substring(uint32_t s, uint32_t a, uint32_t b) { LN_VM; return ln_part_of(vm, s, LQ_substring, a, b); }
LN_IN int ln_same_bytes(const uint8_t *a, const uint8_t *b, uint32_t n) {
    for (; n >= 8u; n -= 8u, a += 8, b += 8) { uint64_t x, y; memcpy(&x, a, 8); memcpy(&y, b, 8); if (x != y) return 0; }
    for (; n != 0; n--) if (*a++ != *b++) return 0;
    return 1;
}
LN_LEAF_STORE uint32_t lq_startsWith(uint32_t s, uint32_t t) {
    LN_VM;
    const uint8_t *a, *b;
    uint32_t n, m;
    if (UNLIKELY(ln_std[LQ_startsWith] == 1u) || !ln_text(vm, s, &a, &n) || !ln_text(vm, t, &b, &m)) return SV_EMPTY;
    return SVB(m <= n && ln_same_bytes(a, b, m));
}
LN_LEAF_STORE uint32_t lq_endsWith(uint32_t s, uint32_t t) {
    LN_VM;
    const uint8_t *a, *b;
    uint32_t n, m;
    if (UNLIKELY(ln_std[LQ_endsWith] == 1u) || !ln_text(vm, s, &a, &n) || !ln_text(vm, t, &b, &m)) return SV_EMPTY;
    return SVB(m <= n && ln_same_bytes(a + (n - m), b, m));
}
LN_LEAF_STORE uint32_t lq_localeCompare(uint32_t s, uint32_t t) {
    LN_VM;
    const uint8_t *a, *b;
    uint32_t n, m;
    if (UNLIKELY(ln_std[LQ_localeCompare] == 1u) || UNLIKELY(vm->has_collation != 0u) || UNLIKELY(TAG(t) != STAG_STRING)) return SV_EMPTY;
    if (s == t) return STAG_SMI;
    if (UNLIKELY(!ln_text(vm, s, &a, &n)) || UNLIKELY(!ln_text(vm, t, &b, &m)) || UNLIKELY(n > 256u || m > 256u)) return SV_EMPTY;
    uint32_t ml = n < m ? n : m;
    int c = ml != 0 ? memcmp(a, b, ml) : 0;
    return c < 0 ? SMI(-1) : c > 0 ? SMI(1) : n < m ? SMI(-1) : n > m ? SMI(1) : STAG_SMI;
}
LN_LEAF_STORE uint32_t lq_join(uint32_t o, uint32_t sep) {
    LN_VM;
    if (UNLIKELY(!LN_STANDARD(o, LQ_join)) || UNLIKELY(vm->join_active != 0)) return SV_EMPTY;
    uint64_t h = LH(o);
    if (UNLIKELY((h & (0xffu | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY)) return SV_EMPTY;
    uint32_t alen = (uint32_t)(h >> 32);
    if (UNLIKELY(alen > 4096u)) return SV_EMPTY;
    uint32_t need = (alen >> 10) << 10;
    if (UNLIKELY(need != 0 && vm->fuel_budget_left <= need)) return SV_EMPTY;
    const uint8_t *sep_p = (const uint8_t *)",";
    uint32_t sep_len = 1u;
    if (sep != SV_UNDEFINED) {
        if (UNLIKELY(!ln_text(vm, sep, &sep_p, &sep_len)) || UNLIKELY(sep_len > 2048u)) return SV_EMPTY;
    }
    if (alen == 0u) return vm->empty_str != 0 ? vm->empty_str | STAG_STRING : SV_EMPTY;
    uint32_t st = LF(o + OFF_ARR_STORAGE);
    if (UNLIKELY(((uint32_t)h >> 16) != 1u) || UNLIKELY(st == 0) || UNLIKELY(LF(st + OFF_SVA_LEN) < alen)) return SV_EMPTY;
    const uint32_t *svs = (const uint32_t *)(cage + st + OFF_SVA_SLOTS);
    if (alen == 1u) {
        uint32_t sv0 = svs[0];
        if (LIKELY(TAG(sv0) == STAG_STRING)) return sv0;
        if (sv0 == SV_NULL || sv0 == SV_UNDEFINED) return vm->empty_str != 0 ? vm->empty_str | STAG_STRING : SV_EMPTY;
    }
    uint64_t total64 = (uint64_t)sep_len * (alen - 1u);
    if (UNLIKELY(total64 > 65536u)) return SV_EMPTY;
    uint32_t total = (uint32_t)total64;
    int all_inline = 1;
    for (uint32_t i = 0u; i < alen; i++) {
        uint32_t sv = svs[i];
        if (LIKELY(TAG(sv) == STAG_STRING)) {
            uint32_t sp = sv - STAG_STRING;
            uint64_t sh = LH(sp);
            uint32_t el;
            if (LIKELY((sh & (0xffu | FLAG_TWO_BYTE)) == CELL_STRING_INLINE)) el = (uint32_t)(sh >> 32);
            else {
                const uint8_t *ep;
                if (UNLIKELY(!ln_text(vm, sv, &ep, &el))) return SV_EMPTY;
                all_inline = 0;
            }
            if (UNLIKELY(el > 65536u - total)) return SV_EMPTY;
            total += el;
            continue;
        }
        all_inline = 0;
        if (sv == SV_NULL || sv == SV_UNDEFINED) continue;
        if (TAG(sv) == STAG_SMI) {
            uint8_t nb[12]; uint32_t nl = inline_fmt_i32_ascii((int32_t)sv >> 3, nb);
            if (UNLIKELY(nl > 65536u - total)) return SV_EMPTY;
            total += nl;
            continue;
        }
        if (sv == SV_TRUE || sv == SV_FALSE) {
            uint32_t nl = sv == SV_TRUE ? 4u : 5u;
            if (UNLIKELY(nl > 65536u - total)) return SV_EMPTY;
            total += nl;
            continue;
        }
        return SV_EMPTY;
    }
    if (total == 0u) {
        if (need != 0) vm->fuel_budget_left -= need;
        return vm->empty_str != 0 ? vm->empty_str | STAG_STRING : SV_EMPTY;
    }
    uint32_t sz = (OFF_STR_INLINE_DATA + total + 7u) & ~7u;
    uint32_t p = ln_bump(vm, sz);
    if (UNLIKELY(p == 0)) return SV_EMPTY;
    LH(p) = (uint64_t)CELL_STRING_INLINE | ((uint64_t)total << 32);
    LW(p + 8u) = (uint64_t)total << 32;
    LW(p + sz - 8u) = 0;
    uint8_t *out = cage + p + OFF_STR_INLINE_DATA;
    uint8_t sep0 = sep_len != 0 ? sep_p[0] : 0;
    if (LIKELY(all_inline)) {
        for (uint32_t i = 0u; i < alen; i++) {
            if (i != 0 && sep_len != 0) {
                if (LIKELY(sep_len == 1u)) *out++ = sep0;
                else { ibex_append_bytes(out, sep_p, sep_len); out += sep_len; }
            }
            uint32_t sp = svs[i] - STAG_STRING, el = (uint32_t)(LH(sp) >> 32);
            if (LIKELY(el != 0)) {
                const uint8_t *ep = cage + sp + OFF_STR_INLINE_DATA;
                if (LIKELY(el <= 64u)) ibex_append_bytes(out, ep, el);
                else memcpy(out, ep, el);
                out += el;
            }
        }
    } else for (uint32_t i = 0u; i < alen; i++) {
        if (i != 0 && sep_len != 0) {
            if (LIKELY(sep_len == 1u)) *out++ = sep0;
            else { ibex_append_bytes(out, sep_p, sep_len); out += sep_len; }
        }
        uint32_t sv = svs[i];
        if (LIKELY(TAG(sv) == STAG_STRING)) {
            uint32_t sp = sv - STAG_STRING;
            uint64_t sh = LH(sp);
            const uint8_t *ep; uint32_t el;
            if (LIKELY((sh & (0xffu | FLAG_TWO_BYTE)) == CELL_STRING_INLINE)) { el = (uint32_t)(sh >> 32); ep = cage + sp + OFF_STR_INLINE_DATA; }
            else ln_text(vm, sv, &ep, &el);
            if (LIKELY(el != 0)) {
                if (LIKELY(el <= 64u)) ibex_append_bytes(out, ep, el);
                else memcpy(out, ep, el);
                out += el;
            }
        } else if (sv == SV_NULL || sv == SV_UNDEFINED) {
        } else if (TAG(sv) == STAG_SMI) {
            out += inline_fmt_i32_ascii((int32_t)sv >> 3, out);
        } else if (sv == SV_TRUE) {
            memcpy(out, "true", 4); out += 4;
        } else {
            memcpy(out, "false", 5); out += 5;
        }
    }
    if (need != 0) vm->fuel_budget_left -= need;
    return p | STAG_STRING;
}
/* The first place of `b` in a short text `a`, or -1. Eight bytes at a time as long as there are so many. */
LN_IN int32_t ln_place(const uint8_t *a, uint32_t n, const uint8_t *b, uint32_t m) {
    const uint64_t each = UINT64_C(0x0101010101010101);
    if (m == 0) return 0;
    for (uint32_t i = 0; i + m <= n; i++) {
        if (i + 8u <= n) {
            uint64_t w;
            memcpy(&w, a + i, 8);
            w ^= b[0] * each;
            if ((w = (w - each) & ~w & each << 7) == 0) { i += 7u; continue; }
            if ((i += (uint32_t)__builtin_ctzll(w) >> 3) + m > n) return -1;
        }
        if (a[i] == b[0] && ln_same_bytes(a + i, b, m)) return (int32_t)i;
    }
    return -1;
}
/* The first place of a value among the elements of a packed array, or -1. -2 when this does not tell. The runtime charges
 * for a search in more than 4096. */
LN_IN int32_t ln_place_of(VmState *vm, uint32_t o, uint32_t form, uint32_t v) {
    const uint8_t *cage = LN_CAGE;
    uint64_t h = LH(o);
    uint32_t n = (uint32_t)(h >> 32), st = LF(o + OFF_ARR_STORAGE);
    if (!LN_STANDARD(o, form) || (h & (0xffu | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY || TAG(v) == STAG_BIGINT) return -2;
    if (n == 0) return -1;
    if (n > 4096u || st == 0 || n > LF(st + OFF_SVA_LEN)) return -2;
    if ((uint16_t)(h >> 16) == 0) {
        double d;
        if (!ln_f64(cage, v, &d)) return -1;
        for (uint32_t i = 0; i < n; i++) if (u64_to_f64(LW(st + 16u + i * 8u)) == d) return (int32_t)i;
        return d == d ? -1 : -2;
    }
    if ((uint16_t)(h >> 16) != 1u) return -2;
    /* -0 is in a box and the same as 0. */
    if (TAG(v) == STAG_BOXED_DOUBLE && u64_to_f64(LW(v - STAG_BOXED_DOUBLE + 8u)) == 0) v = SMI(0);
    int deep = TAG(v) == STAG_STRING || TAG(v) == STAG_BOXED_DOUBLE || TAG(v) == STAG_SMI;
    for (uint32_t i = 0; i < n; i++) {
        uint32_t w = LF(st + OFF_SVA_SLOTS + i * 4u);
        if (w == v) return TAG(v) == STAG_BOXED_DOUBLE ? -2 : (int32_t)i;
        if (w == SV_EMPTY || (deep && TAG(w) == STAG_BOXED_DOUBLE)) return -2;
        if (deep && TAG(w) == STAG_STRING && TAG(v) == STAG_STRING && LH(w - STAG_STRING) >> 32 == LH(v - STAG_STRING) >> 32 && ln_same_text(w, v)) return (int32_t)i;
    }
    return -1;
}
LN_IN int32_t ln_where(VmState *vm, uint32_t o, uint32_t v, uint32_t text, uint32_t array) {
    const uint8_t *a, *b, *cage = LN_CAGE;
    uint32_t n, m;
    if (TAG(o) == STAG_STRING) return UNLIKELY(ln_std[text] == 1u) || !ln_text(vm, o, &a, &n) || !ln_text(vm, v, &b, &m) || n > 4096u ? -2 : ln_place(a, n, b, m);
    return ln_kind(cage, o, CELL_ARRAY) ? ln_place_of(vm, o, array, v) : -2;
}
/* The same for a string, an object or a constant, when a look at each element is enough. */
LN_IN int32_t ln_seen(const uint8_t *cage, uint32_t o, uint32_t form, uint32_t v) {
    if (UNLIKELY(TAG(o) != 0) || UNLIKELY((LH(o) & (UINT64_C(0xffff00ff) | FLAG_ARRAY_HAS_INDEX_PROPS)) != (CELL_ARRAY | (1u << 16))) || UNLIKELY(!LN_STANDARD(o, form))) return -2;
    uint32_t st = LF(o + OFF_ARR_STORAGE), n = (uint32_t)(LH(o) >> 32), same;
    if (UNLIKELY(n > 4096u) || UNLIKELY(n > LH(st) >> 32)) return -2;
    const uint8_t *from = cage + st + OFF_SVA_SLOTS, *end = from + n * 4u;
    if (LIKELY(TAG(v) == STAG_STRING)) {
        for (const uint8_t *at = from; at < end; at += 4) {
            uint32_t w = LN_AT(at, 0);
            if (w != v && (TAG(w) != STAG_STRING || LIKELY(LH(w - STAG_STRING) >> 32 != LH(v - STAG_STRING) >> 32))) continue;
            if (w == v || (same = ln_alike(cage, w - STAG_STRING, v - STAG_STRING)) == 1u) return (int32_t)((at - from) >> 2);
            if (same == 2u) return -2;
        }
        return -1;
    }
    if (TAG(v) != 0 && TAG(v) != STAG_IMMEDIATE) return -2;
    for (const uint8_t *at = from; at < end; at += 4) if (LN_AT(at, 0) == v || LN_AT(at, 0) == SV_EMPTY) return LN_AT(at, 0) == v ? (int32_t)((at - from) >> 2) : -2;
    return -1;
}
LN_LEAF_STORE uint32_t ln_includes_far(uint32_t o, uint32_t v) {
    LN_VM;
    int32_t at = ln_where(vm, o, v, LQ_includes, LQ_includes_value);
    return at == -2 ? SV_EMPTY : SVB(at >= 0);
}
LN_LEAF_STORE uint32_t lq_includes(uint32_t o, uint32_t v) {
    LN_VM;
    if (TAG(o) == STAG_STRING) {
        const uint8_t *a, *b; uint32_t n, m;
        if (UNLIKELY(ln_std[LQ_includes] == 1u) || !ln_text(vm, o, &a, &n) || !ln_text(vm, v, &b, &m) || n > 4096u) return SV_EMPTY;
        return SVB(ln_place(a, n, b, m) >= 0);
    }
    int32_t at = ln_seen(cage, o, LQ_includes_value, v);
    return LIKELY(at != -2) ? SVB(at >= 0) : ln_includes_far(o, v);
}
LN_LEAF_STORE uint32_t ln_index_far(uint32_t o, uint32_t v) {
    LN_VM;
    int32_t at = ln_where(vm, o, v, LQ_indexOf, LQ_indexOf_value);
    return at == -2 ? SV_EMPTY : SMI(at);
}
LN_LEAF_STORE uint32_t lq_indexOf(uint32_t o, uint32_t v) {
    LN_VM;
    if (TAG(o) == STAG_STRING) {
        const uint8_t *a, *b; uint32_t n, m;
        if (UNLIKELY(ln_std[LQ_indexOf] == 1u) || !ln_text(vm, o, &a, &n) || !ln_text(vm, v, &b, &m) || n > 4096u) return SV_EMPTY;
        return SMI(ln_place(a, n, b, m));
    }
    int32_t at = ln_seen(cage, o, LQ_indexOf_value, v);
    return LIKELY(at != -2) ? SMI(at) : ln_index_far(o, v);
}

/* @ref LLP 0003#2 — one pass over a short text, for the charge of the runtime. `form` is the method that asks. A match
 * whose place or parts it needs goes to the runtime. */
LN_IN uint32_t ln_scan(VmState *vm, const RegExpFastEntry *fe, uint32_t flags, uint32_t o, uint32_t s, uint32_t form) {
    uint8_t *cage = LN_CAGE;
    int moves = (form == LQ_test || form == LQ_exec) && (flags & 33u) != 0;
    uint32_t start = moves && (int32_t)LF(o + 20u) > 0 ? LF(o + 20u) >> 3 : 0;
    RegExpScan span;
    int hit = ibex_regexp_scan(vm, cage, fe, flags, s - STAG_STRING, start, moves || form == LQ_search, &span);
    if (UNLIKELY(hit < 0) || (hit > 0 && (form == LQ_exec || form == LQ_match))) return SV_EMPTY;
    ibex_charge_regexp_scan(vm, span);
    if (moves) LF(o + 20u) = SMI(hit ? span.end : 0);
    return form == LQ_test ? SVB(hit) : form == LQ_search ? SMI(hit ? span.index : -1) : SV_NULL;
}
LN_LEAF_STORE uint32_t ln_scan_far(uint32_t o, uint32_t s, uint32_t form) { LN_VM; return ln_scan(vm, ln_pattern(vm, o), LF(o + 16u), o, s, form); }
LN_LEAF_STORE uint32_t lq_scan(uint32_t o, uint32_t s, uint32_t form) {
    LN_VM;
    const RegExpFastEntry *fe;
    if (UNLIKELY(ln_std[form] == 1u) || TAG(o) != 0 || UNLIKELY(TAG(s) != STAG_STRING) || (fe = ln_pattern(vm, o)) == NULL
        || (form != LQ_exec && UNLIKELY(vm->regexp_replace_valid_epoch != vm->proto_epoch)) || (form == LQ_match && (LF(o + 16u) & 33u))) return SV_EMPTY;
    /* The search for a byte is a call. */
    return fe->kind == 3u ? ln_scan_far(o, s, form) : ln_scan(vm, fe, LF(o + 16u), o, s, form);
}
/* `/pattern/flags.test(s)` */
LN_LEAF_STORE uint32_t lq_test_literal(uint32_t pattern, uint32_t flags, uint32_t s) {
    LN_VM;
    const RegExpCtorEntry *e = regexp_ctor_lookup(vm, pattern - STAG_STRING, flags == SV_UNDEFINED ? 0 : flags - STAG_STRING);
    if (UNLIKELY(e == NULL) || e->src_str == 0 || (e->flags & 33u) || e->compiled_id >= vm->num_regexp_fast || UNLIKELY(TAG(s) != STAG_STRING) || UNLIKELY(vm->regexp_replace_valid_epoch != vm->proto_epoch)) return SV_EMPTY;
    const RegExpFastEntry *fe = &vm->regexp_fast[e->compiled_id];
    return fe->kind == 3u ? SV_EMPTY : ln_scan(vm, fe, e->flags, 0, s, LQ_test);
}
LN_LEAF_STORE uint32_t lq_literal(uint32_t pattern, uint32_t flags) {
    LN_VM;
    const RegExpCtorEntry *e = regexp_ctor_lookup(vm, pattern - STAG_STRING, flags == SV_UNDEFINED ? 0 : flags - STAG_STRING);
    uint32_t p;
    if (UNLIKELY(e == NULL) || e->src_str == 0 || (p = ln_bump(vm, 32u)) == 0) return SV_EMPTY;
    LH(p) = CELL_REGEXP | (uint64_t)e->compiled_id << 32;
    LW(p + 8u) = vm->regexp_proto | (uint64_t)e->src_str << 32;
    LW(p + 16u) = e->flags | (uint64_t)STAG_SMI << 32;
    LW(p + 24u) = 0;
    return p;
}
LN_IN int ln_lacks_byte(const uint8_t *p, uint32_t n, uint8_t b) {
    uint64_t all = b * UINT64_C(0x0101010101010101), w;
    if (n < 8u) { for (uint32_t i = 0; i < n; i++) if (p[i] == b) return 0; return 1; }
    for (uint32_t i = 0;; i = i + 16u <= n ? i + 8u : n - 8u) {
        memcpy(&w, p + i, 8);
        w ^= all;
        if ((w - UINT64_C(0x0101010101010101)) & ~w & UINT64_C(0x8080808080808080)) return 0;
        if (i + 8u == n) return 1;
    }
}
/* `s.split(sep)` for short one-byte text and string or one-pass regexp delimiter. */
LN_LEAF_STORE uint32_t lq_split(uint32_t s, uint32_t sep) {
    LN_VM;
    uint64_t r;
    return LIKELY(ln_std[LQ_split] != 1u) && inline_try_str_split_fast(vm, cage, UNP(s), UNP(sep), &r) ? (uint32_t)r : SV_EMPTY;
}
/* `s.replace(o, by)` without a match */
LN_LEAF_STORE uint32_t lq_replace(uint32_t s, uint32_t o, uint32_t by) {
    LN_VM;
    const RegExpFastEntry *fe;
    const uint8_t *data;
    uint32_t n;
    if (UNLIKELY(ln_std[LQ_replace] == 1u) || TAG(o) != 0 || (fe = ln_pattern(vm, o)) == NULL || !fe->flat_replace || (LF(o + 16u) & 32u)
        || UNLIKELY(vm->regexp_replace_valid_epoch != vm->proto_epoch) || !ln_text(vm, s, &data, &n) || n > 65536u) return SV_EMPTY;
    if (TAG(by) == STAG_STRING ? (LH(by - STAG_STRING) & FLAG_TWO_BYTE) != 0 : TAG(by) != 0 || ((uint8_t)LH(by) != CELL_CLOSURE && (uint8_t)LH(by) != CELL_NATIVE_FN)) return SV_EMPTY;
    if (fe->kind == 3u || fe->kind == 5u) {
        if (!ln_lacks_byte(data, n, (uint8_t)fe->aux)) return SV_EMPTY;
    } else if (fe->kind == 1u || fe->kind == 6u || fe->kind == 7u) {
        for (uint32_t i = 0; i < n; i++) {
            uint8_t c = data[i];
            if (c >= 128u ? fe->aux != 0 : ((c < 64u ? fe->mask_lo : fe->mask_hi) >> (c & 63u)) & 1u) return SV_EMPTY;
        }
    } else return SV_EMPTY;
    if (LF(o + 16u) & 1u) LF(o + 20u) = STAG_SMI;
    ibex_charge_regexp_scan(vm, (RegExpScan){0, 0, n * 32u});
    return s;
}
/* `o.exec(a)` or `o.replace(a, b)` for its effects: nobody reads the result. */
LN_LEAF_STORE uint32_t lq_unread(uint32_t form, uint32_t o, uint32_t a, uint32_t b, uint32_t argc) {
    LN_VM;
    uint64_t w[2] = { UNP(a), UNP(b) }, r;
    return LIKELY(ln_std[form] != 1u) && (form == LQ_replace || ln_pattern(vm, o) != NULL) && ibex_aot_call_regexp(vm, cage, UNP(ln_fn[form]), UNP(o), w, argc, 1, &r) ? SV_UNDEFINED : SV_EMPTY;
}
LN_IN uint32_t ln_whole(const uint8_t *cage, uint32_t v, double most) {
    double d;
    return SVB(TAG(v) == STAG_SMI || (TAG(v) == STAG_BOXED_DOUBLE && ln_f64(cage, v, &d) && fabs(d) <= most && trunc(d) == d));
}
LN_LEAF_STORE uint32_t lq_keys(uint32_t o) {
    LN_VM;
    return ln_kind(cage, o, CELL_OBJECT) ? ln_keys(vm, o) : SV_EMPTY;
}
/* `for (k in o)` over the own keys of a plain object. */
/* The object of a loop over names, which needs no wrapper if no proxy is on its prototype chain. */
LN_LEAF_STORE uint32_t lq_for_in_target(uint32_t o) {
    LN_VM;
    if (!ln_kind(cage, o, CELL_OBJECT)) return SV_EMPTY;
    uint32_t proto = LF(o + OFF_OBJ_PROTO);
    return proto == 0 || proto == vm->object_proto ? o : SV_EMPTY;
}
LN_LEAF_STORE uint32_t lq_for_in(uint32_t o) {
    LN_VM;
    if (!ln_kind(cage, o, CELL_OBJECT)) return SV_EMPTY;
    uint32_t proto = LF(o + OFF_OBJ_PROTO);
    return proto == 0 || (proto == vm->object_proto && vm->for_in_clean_epoch == vm->proto_epoch) ? ln_keys(vm, o) : SV_EMPTY;
}
/* `k in o` */
LN_BY_NAME(lq_in, LN_HAS, TAG(k) == STAG_SMI && ln_at(cage, o, k) != SV_EMPTY ? SV_TRUE : SV_EMPTY)

/* A private member of `o`, which the object `brand` stands for. */
LN_LEAF_STORE uint32_t lq_private(uint32_t brand, uint32_t o) {
    LN_VM;
    if (!ln_kind(cage, brand, CELL_OBJECT) || !ln_kind(cage, o, CELL_OBJECT)) return SV_EMPTY;
    uint32_t bs = (uint32_t)(LH(brand) >> 32), ts = (uint32_t)(LH(o) >> 32);
    const PrivBrandEntry *e = &vm->priv_brand_cache[((bs * 2654435761u) ^ (ts * 40503u)) & 63u];
    return LIKELY(e->brand_shape == bs) && LIKELY(e->target_shape == ts) && LIKELY(e->slot < (uint32_t)LH(o) >> 16) ? LF(o + OFF_OBJ_SLOTS + e->slot * 4u) : SV_EMPTY;
}

/* `le` says which end of a number comes first. */
#define LN_ENDS(le) ((le) == SV_TRUE || (le) == SV_FALSE || (le) == SV_UNDEFINED)
LN_IN uint32_t ln_view_read(VmState *vm, uint32_t o, uint32_t i, uint32_t le, uint32_t k) {
    const uint8_t *data;
    if (UNLIKELY((i & 0x80000007u) != STAG_SMI) || (k > 1u && UNLIKELY(!LN_ENDS(le))) || UNLIKELY((data = ln_range(vm, o, i >> 3, dataview_width(k), 0)) == NULL)) return SV_EMPTY;
    if (k == 1u) return SMI(*data);
    double d = dataview_number(data, k, le == SV_TRUE);
    /* An integer, whose value needs no test of its fraction. */
    return k < 6u && LIKELY(fabs(d) < 268435456.0) ? SMI((int32_t)d) : ln_small(vm, d);
}
LN_IN uint32_t ln_view_write(VmState *vm, uint32_t o, uint32_t i, uint32_t v, uint32_t le, uint32_t k) {
    const uint8_t *cage = LN_CAGE;
    uint8_t *data;
    double d;
    if (UNLIKELY((i & 0x80000007u) != STAG_SMI) || (k > 1u && UNLIKELY(!LN_ENDS(le))) || UNLIKELY((data = ln_range(vm, o, i >> 3, dataview_width(k), 1)) == NULL)) return SV_EMPTY;
    if (k < 2u && LIKELY(TAG(v) == STAG_SMI)) { *data = (uint8_t)(v >> 3); return SV_UNDEFINED; }
    if (UNLIKELY(!ln_f64(cage, v, &d))) return SV_EMPTY;
    dataview_store_number(data, k, le == SV_TRUE, d);
    return SV_UNDEFINED;
}
#define LN_VIEW_FORM(name, k) \
    LN_LEAF_STORE uint32_t lq_get##name(uint32_t o, uint32_t i, uint32_t le) { LN_VM; return ln_view_read(vm, o, i, le, k); } \
    LN_LEAF_STORE uint32_t lq_set##name(uint32_t o, uint32_t i, uint32_t v, uint32_t le) { LN_VM; return ln_view_write(vm, o, i, v, le, k); }
LN_VIEW_FORM(Int8, 0u) LN_VIEW_FORM(Uint8, 1u) LN_VIEW_FORM(Int16, 2u) LN_VIEW_FORM(Uint16, 3u)
LN_VIEW_FORM(Int32, 4u) LN_VIEW_FORM(Uint32, 5u) LN_VIEW_FORM(Float32, 6u) LN_VIEW_FORM(Float64, 7u)
