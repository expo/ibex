/* Second part of `lean.h`: elements, allocation, arithmetic and conditions. */
/* SV_EMPTY means the fast path missed. */
LN_IN uint32_t ln_elem(const uint8_t *cage, uint32_t o, uint32_t i) {
    if (UNLIKELY(TAG(o) != 0)) return SV_EMPTY;
    uint64_t h = LH(o);
    if (UNLIKELY((uint8_t)h != CELL_ARRAY) || UNLIKELY(((uint32_t)h & 0xffff0000u) == 0)) return SV_EMPTY;
    /* The storage never counts more elements than the array, and the zeros at the start of the cage stand for none. */
    uint32_t st = LF(o + OFF_ARR_STORAGE);
    if (UNLIKELY(i >= LF(st + OFF_SVA_LEN))) return SV_EMPTY;
    return LF(st + OFF_SVA_SLOTS + i * 4u);
}

LN_IN uint32_t ln_at(const uint8_t *cage, uint32_t o, uint32_t k) {
    if (UNLIKELY((k & 0x80000007u) != STAG_SMI)) return SV_EMPTY;
    return ln_elem(cage, o, k >> 3);
}
LN_LEAF uint32_t ln_same_text(uint32_t a, uint32_t b);
/* Whether the strings `a` and `b` of one length have the same text: 2 when that takes more than a look at short ones,
 * whose cells are padded to eight bytes. */
LN_IN uint32_t ln_alike(const uint8_t *cage, uint32_t a, uint32_t b) {
    uint64_t h = LH(a);
    uint32_t n = (uint32_t)(h >> 32);
    if (UNLIKELY(h != LH(b)) || UNLIKELY((h & (0xffu | FLAG_TWO_BYTE)) != CELL_STRING_INLINE) || UNLIKELY(n == 0)) return 2;
    uint64_t x = LW(a + OFF_STR_INLINE_DATA) ^ LW(b + OFF_STR_INLINE_DATA), y, z;
    if (n <= 8u) return x << (64u - n * 8u) == 0;
    memcpy(&y, cage + a + n + OFF_STR_INLINE_DATA - 8u, 8); memcpy(&z, cage + b + n + OFF_STR_INLINE_DATA - 8u, 8);
    return (x | (y ^ z)) != 0 ? 0 : n <= 16u ? 1 : 2;
}
/* The interpreter keeps what it knows about the string keys of a shape in tables. An entry has two words: the shape
 * with the key, and a PIC kind with a slot and another object or shape. An interned key is the very string of its
 * entry, which is right wherever it stands. Any string holds its hash after the first lookup. */
#define LN_WHO(h, k) ((h) >> 32 | (uint64_t)((k) - STAG_STRING) << 32)
LN_IN const LWide *ln_first(const uint8_t *cage, const ByValEntry *t, uint64_t h, uint32_t k) {
    return (const LWide *)(const void *)&t[(((uint32_t)(h >> 32) * 2654435761u) ^ (LF(k - STAG_STRING + 8u) * 40503u)) & 4094u];
}
/* The entry in one of its two places, or the first one with another string that has the same short text. The key of
 * an entry can also be an index or nothing. */
LN_IN const LWide *ln_second(const uint8_t *cage, const ByValEntry *t, uint64_t h, uint32_t k) {
    const LWide *e = ln_first(cage, t, h, k);
    uint32_t key = (uint32_t)(e->v >> 32);
    if (e->v == LN_WHO(h, k)) return e;
    if ((uint32_t)e->v == h >> 32 && key - 1u < 0x7fffffffu && ln_alike(cage, key, k - STAG_STRING) == 1u) return e;
    return e[2].v == LN_WHO(h, k) ? e + 2 : NULL;
}
LN_LEAF const LWide *ln_third(const ByValEntry *t, uint64_t h, uint32_t k) { LN_VM; return (const LWide *)(const void *)inline_by_val_lookup_2way(vm, cage, t, (uint32_t)(h >> 32), k - STAG_STRING); }
/* What an entry tells about its key in `o`: the value, whether there is one, or whether `o` itself has it. SV_EMPTY when
 * that is not enough. */
enum { LN_GET, LN_HAS, LN_HAS_OWN };
LN_IN uint32_t ln_tells(const uint8_t *cage, uint32_t o, uint64_t what, int ask) {
    uint32_t kind = (uint32_t)what >> 24, slot = (uint32_t)what & 0xffffffu, from = kind == PIC_OWN_INLINE ? o : (uint32_t)(what >> 32);
    if (ask != LN_GET) {
        if ((1u << PIC_OWN_INLINE | 1u << PIC_OWN_GETTER) >> kind & 1u) return SV_TRUE;
        if ((1u << PIC_PROTO_INLINE | 1u << PIC_PROTO_OVERFLOW | 1u << PIC_PROTO_GETTER) >> kind & 1u) return ask == LN_HAS ? SV_TRUE : SV_FALSE;
        return kind == PIC_ABSENT && from == 0 ? SV_FALSE : SV_EMPTY;
    }
    if (kind == PIC_ABSENT) return SV_UNDEFINED;
    if (UNLIKELY(!((1u << PIC_OWN_INLINE | 1u << PIC_PROTO_INLINE | 1u << PIC_PROTO_OVERFLOW) >> kind & 1u))) return SV_EMPTY;
    uint32_t cap = (uint32_t)LH(from) >> 16;
    return LIKELY(slot < cap) ? LF(from + OFF_OBJ_SLOTS + slot * 4u) : ln_overflow_slot(cage, from, OFF_OBJ_SLOTS + (slot - cap) * 4u);
}
/* Such a leaf for the string `k`. `other` is its result for any other key. */
#define LN_BY_NAME(name, ask, other) \
    LN_LEAF_STORE uint32_t name##_third(uint32_t o, uint32_t k) { \
        LN_VM; \
        const LWide *e = ln_third(vm->by_val_get, LH(o), k); \
        return e != NULL ? ln_tells(cage, o, e[1].v, ask) : SV_EMPTY; \
    } \
    LN_LEAF_STORE uint32_t name##_second(uint32_t o, uint32_t k) { \
        LN_VM; \
        const LWide *e = ln_second(cage, vm->by_val_get, LH(o), k); \
        return e != NULL ? ln_tells(cage, o, e[1].v, ask) : name##_third(o, k); \
    } \
    LN_LEAF_STORE uint32_t name(uint32_t o, uint32_t k) { \
        LN_VM; \
        if (UNLIKELY(TAG(k) != STAG_STRING)) return other; \
        if (UNLIKELY(TAG(o) != 0) || UNLIKELY((uint8_t)LH(o) != CELL_OBJECT)) return SV_EMPTY; \
        uint64_t h = LH(o); \
        const LWide *e = ln_first(cage, vm->by_val_get, h, k); \
        uint32_t slot = (uint32_t)e[1].v - ((uint32_t)PIC_OWN_INLINE << 24); \
        if (UNLIKELY(e->v != LN_WHO(h, k))) return name##_second(o, k); \
        return (ask) == LN_GET && LIKELY(slot < (uint32_t)h >> 16) ? LF(o + OFF_OBJ_SLOTS + slot * 4u) : ln_tells(cage, o, e[1].v, ask); \
    }
LN_COLD uint32_t ln_gbv_slow(LRoot *top, uint32_t o, uint32_t k) {
    LN_VM;
    if (LN_PROXY(o)) return ln_proxy_get(top, o, k, -1);
    ENTER();
    uint64_t ov = UNP(o), kv = UNP(k), r;
    if (ibex_aot_compact_get_by_val(vm, cage, ov, kv, &r)) return ln_pack(vm, r);
    return ln_ret(vm, ibex_slow_get_by_val(vm, ov, kv));
}
/* Element `i` of a typed array over a live buffer of a fixed length, else NULL. The buffer takes the lengths of its
 * arrays with it, so a length tells that the handle is live. */
LN_IN uint8_t *ln_view(const VmState *vm, uint32_t o, uint64_t h, uint32_t i, uint32_t *kind, int write) {
    static const uint8_t shifts[16] = { 0, 0, 0, 1, 1, 2, 2, 2, 3, 31, 31, 31, 31, 31, 31, 31 };
    const uint8_t *cage = LN_CAGE;
    uint32_t buffer = LF(o + OFF_TA_BUFFER), handle = LF(o + OFF_TA_EPT), k = (uint16_t)(h >> 16);
    *kind = k;
    if (UNLIKELY(i >= h >> 32) || UNLIKELY(h & FLAG_TA_AUTO_LEN) || UNLIKELY(k > 8u) || UNLIKELY(handle - 1u >= EPT_ARENA_BIT - 1u) || UNLIKELY(LF(buffer + OFF_AB_EPT) != handle)
        || UNLIKELY(LH(buffer) & (FLAG_AB_RESIZABLE | FLAG_AB_SHARED))) return NULL;
    const EptEntry *e = &vm->ept_entries[handle & EPT_INDEX_MASK];
    if (write && UNLIKELY((uint8_t)e->tag_flags != EPT_KIND_BUFFER)) return NULL;
    return (uint8_t *)e->ptr + LF(o + OFF_TA_BYTE_OFFSET) + ((size_t)i << shifts[k]);
}
LN_IN int64_t ln_view_int(const uint8_t *p, uint32_t kind) {
    uint32_t w; uint16_t t;
    if (kind >= 5u) { memcpy(&w, p, 4); return kind == 5u ? (int64_t)(int32_t)w : (int64_t)w; }
    if (kind >= 3u) { memcpy(&t, p, 2); return kind == 3u ? (int64_t)(int16_t)t : (int64_t)t; }
    return kind == 1u ? (int64_t)(int8_t)*p : (int64_t)*p;
}
LN_IN double ln_view_double(const uint8_t *p, uint32_t kind) {
    double d; float f;
    if (kind == 8u) { memcpy(&d, p, 8); return d; }
    if (kind == 7u) { memcpy(&f, p, 4); return (double)f; }
    return (double)ln_view_int(p, kind);
}
/* The number at an index of an array of doubles or a typed array, else ETAG_EMPTY. */
LN_LEAF_STORE uint64_t ln_view_at(uint32_t o, uint32_t i) {
    LN_VM;
    uint32_t kind;
    uint64_t w;
    const uint8_t *p = ln_view(vm, o, LH(o), i, &kind, 0);
    if (LIKELY(p != NULL)) return f64_to_u64(ln_view_double(p, kind));
    return inline_ta_get(vm, cage, cage + o, (uint32_t)LH(o), i, &w) ? w : ETAG_EMPTY;
}
LN_IN uint64_t ln_number_at(VmState *vm, uint32_t o, uint32_t k) {
    const uint8_t *cage = LN_CAGE;
    if (UNLIKELY(TAG(o) != 0 || (k & 0x80000007u) != STAG_SMI)) return ETAG_EMPTY;
    uint64_t h = LH(o);
    uint32_t i = k >> 3, st;
    if (UNLIKELY(i >= h >> 32)) return ETAG_EMPTY;
    if ((uint8_t)h == CELL_TYPED_ARRAY) return ln_view_at(o, i);
    if ((uint8_t)h != CELL_ARRAY || ((uint32_t)h >> 16) != 0 || (st = LF(o + OFF_ARR_STORAGE)) == 0 || i >= LF(st + OFF_SVA_LEN)) return ETAG_EMPTY;
    return f64_to_u64(u64_to_f64(LW(st + 16u + i * 8u)));
}
/* Store a number at an index of such an array, or return 0. */
LN_LEAF_STORE int ln_put_number(uint32_t o, uint32_t k, double d) {
    LN_VM;
    if (UNLIKELY(TAG(o) != 0 || (k & 0x80000007u) != STAG_SMI)) return 0;
    uint64_t h = LH(o);
    uint32_t i = k >> 3, st;
    if (UNLIKELY(i >= h >> 32)) return 0;
    if ((uint8_t)h == CELL_TYPED_ARRAY) {
        uint32_t kind, w;
        uint8_t *p = ln_view(vm, o, h, i, &kind, 1);
        uint64_t bits = f64_to_u64(d);
        float f = (float)u64_to_f64(bits);
        if (p == NULL || kind == 2u) return inline_ta_put(vm, cage, cage + o, (uint32_t)h, i, bits);
        if (kind == 8u) { memcpy(p, &bits, 8); return 1; }
        if (kind == 7u) { memcpy(p, &f, 4); return 1; }
        w = (uint32_t)js_to_i32(d);
        memcpy(p, &w, kind < 2u ? 1u : kind < 5u ? 2u : 4u);
        return 1;
    }
    if ((h & UINT64_C(0xffff00ff)) != CELL_ARRAY || (h & 0xff00u & ~(uint64_t)FLAG_REMEMBERED) || (st = LF(o + OFF_ARR_STORAGE)) == 0 || i >= LF(st + OFF_SVA_LEN)) return 0;
    LW(st + 16u + i * 8u) = f64_to_u64(d);
    return 1;
}
LN_IN int ln_f64(const uint8_t *cage, uint32_t v, double *out);
LN_COLD uint32_t ln_box(LRoot *top, double r);
LN_IN uint32_t ln_num(VmState *vm, LRoot *top, double r);
/* Whether a new element cannot meet a setter in a prototype, and the length stays a small integer. */
LN_IN int ln_clean(const VmState *vm, uint32_t o) {
    const uint8_t *cage = LN_CAGE;
    return vm->array_push_clean_epoch == vm->proto_epoch && (uint8_t)LH(o) == CELL_ARRAY && LH(o) >> 32 < (1u << 28) - 256u && LF(o + OFF_ARR_PROTO) == vm->array_proto;
}
LN_IN uint32_t ln_small(VmState *vm, double r);
/* The entry for a symbol, which the tables of the interpreter hold among the names. */
#define LN_SYMBOL(table, mask, shape, name) (&(table)[(((shape) * 2654435761u) ^ ((name) * 40503u)) & (mask)])
LN_LEAF_STORE uint32_t ln_at_symbol(uint32_t o, uint32_t k) {
    LN_VM;
    uint64_t key = ln_key(vm, o);
    uint32_t shape = (uint32_t)(key >> 32), name = (k >> 4) | 0x80000000u, cap = (uint32_t)key >> 16;
    const MegaGetEntry *m = LN_SYMBOL(vm->mega_get, 4094u, shape, name);
    if (m->shape_id != shape || m->mod_key != name) m++;
    if (m->shape_id != shape || m->mod_key != name || (k & 8u) || key == LN_NO_KEY) return SV_EMPTY;
    uint32_t kind = m->kind_epoch & 0xffu, slot = kind == PIC_OWN_OVERFLOW ? m->slot + m->aux_u32 : m->slot;
    if (kind == PIC_OWN_INLINE || kind == PIC_OWN_OVERFLOW) {
        if ((uint8_t)key != CELL_OBJECT) return SV_EMPTY;
        return slot < cap ? LF(o + OFF_OBJ_SLOTS + slot * 4u) : ln_overflow_slot(cage, o, OFF_OBJ_SLOTS + (slot - cap) * 4u);
    }
    if ((m->kind_epoch >> 8) != (vm->proto_epoch & 0xffffffu)) return SV_EMPTY;
    if (kind == PIC_ABSENT) return SV_UNDEFINED;
    return kind == PIC_PROTO_INLINE ? LF(m->aux_u32 + OFF_OBJ_SLOTS + slot * 4u) : kind == PIC_PROTO_OVERFLOW ? ln_overflow_slot(cage, m->aux_u32, OFF_OBJ_SLOTS + slot * 4u) : SV_EMPTY;
}

LN_LEAF_STORE uint32_t ln_at_index(uint32_t o, uint32_t k) {
    LN_VM;
    const uint8_t *data;
    uint32_t i = k >> 3, units, bytes, kind;
    if (LIKELY((k & 0x80000007u) == STAG_SMI)) {
        if (TAG(o) == 0 && (uint8_t)LH(o) == CELL_TYPED_ARRAY && LIKELY((data = ln_view(vm, o, LH(o), i, &kind, 0)) != NULL)) {
            if (LIKELY(kind == 0)) return SMI(*data);
            if (kind > 6u) return ln_small(vm, ln_view_double(data, kind));
            int64_t n = ln_view_int(data, kind);
            return LIKELY((uint64_t)(n + (1 << 28)) < (1u << 29)) ? SMI(n) : ln_small(vm, (double)n);
        }
        if (TAG(o) == STAG_STRING) {
            uint32_t s = o - STAG_STRING;
            return !(LH(s) & FLAG_TWO_BYTE) && str_raw_view(vm, cage, cage + s, (uint32_t)LH(s), &data, &units, &bytes) && i < units && data[i] < 128u && vm->ascii_chars[data[i]] != 0
                ? vm->ascii_chars[data[i]] | STAG_STRING : SV_EMPTY;
        }
        /* The table of the string keys holds those of plain objects too. */
        if (TAG(o) == 0 && (uint8_t)LH(o) == CELL_OBJECT) {
            const LWide *e = (const LWide *)(const void *)inline_by_val_get_raw_4way(vm->by_val_get, (uint32_t)(LH(o) >> 32), 0x80000000u | i);
            return e != NULL ? ln_tells(cage, o, e[1].v, LN_GET) : SV_EMPTY;
        }
        uint64_t w = ln_number_at(vm, o, k);
        if (w < FIRST_TAG_BITS) return ln_small(vm, u64_to_f64(w));
        /* A loop asks this first about an array that is longer than its storage. */
        uint32_t v = ln_at(cage, o, k);
        if (v != SV_EMPTY) return v;
    }
    /* No element, neither in a prototype. */
    return TAG(k) == STAG_SMI && TAG(o) == 0 && (uint8_t)LH(o) == CELL_ARRAY && ln_clean(vm, o) && !(LH(o) & FLAG_ARRAY_HAS_INDEX_PROPS)
        && ((int32_t)k < 0 ? (int32_t)k >> 3 >= INT16_MIN && LF(o + OFF_ARR_PROPS) == 0 : i >= LH(o) >> 32 || (uint32_t)LH(o) >> 16 != 0) ? SV_UNDEFINED : SV_EMPTY;
}
/* What `ln_at` does not find, unless that needs a call. */
LN_BY_NAME(lq_at, LN_GET, LIKELY(TAG(k) == STAG_SMI) ? ln_at_index(o, k) : TAG(k) == STAG_SYM_OR_CAP ? ln_at_symbol(o, k) : SV_EMPTY)
LN_NI uint32_t ln_gbv(LRoot *top, uint32_t o, uint32_t k) {
    LN_VM;
    uint32_t v = ln_at(cage, o, k);
    if (v == SV_EMPTY) v = lq_at(o, k);
    return v != SV_EMPTY ? v : ln_gbv_slow(top, o, k);
}
LN_IN uint32_t ln_bump(VmState *vm, uint32_t size);
/* May a leaf store `v` in the cell `st` with the header `h`, or must the collector first hear of it? */
LN_IN int ln_takes(const VmState *vm, uint32_t st, uint64_t h, uint32_t v) { return LIKELY(ln_young(vm, st)) || (h & FLAG_REMEMBERED) || ln_settled(vm, v); }
/* New storage with twice the room for the `n` elements at `st`, or 0 when the runtime has to make it. */
LN_IN uint32_t ln_roomier(VmState *vm, uint32_t o, uint32_t st, uint32_t n, uint32_t size, uint32_t kind) {
    uint8_t *cage = LN_CAGE;
    uint32_t cap = n < 4u ? 8u : n * 2u, p;
    if (n > 8192u || (!ln_young(vm, o) && !(LH(o) & FLAG_REMEMBERED)) || n != LF(st + OFF_SVA_LEN) || (p = ln_bump(vm, 16u + cap * size)) == 0) return 0;
    LH(p) = kind | ((uint64_t)cap << 32); LW(p + OFF_SVA_LEN) = n;
    for (uint32_t i = 0; i < n * size / 8u; i++) LW(p + 16u + i * 8u) = LW(st + 16u + i * 8u);
    if (size == 4u) {
        if (n & 1u) LF(p + 12u + n * 4u) = LF(st + 12u + n * 4u);
        for (uint32_t i = n; i < cap; i++) LF(p + OFF_SVA_SLOTS + i * 4u) = SV_EMPTY;
    }
    return LF(o + OFF_ARR_STORAGE) = p;
}
/* Append to an array of numbers. An empty one can still take a first value of any kind, since twice as many compact
 * values take the same space. */
LN_LEAF_STORE uint32_t ln_extend_numbers(uint32_t o, uint32_t v) {
    LN_VM;
    uint64_t h = LH(o);
    uint32_t n = (uint32_t)(h >> 32), st = LF(o + OFF_ARR_STORAGE);
    double d;
    if ((h & (UINT64_C(0xffff00ff) | FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY || (uint8_t)LH(st) != CELL_DOUBLE_ARRAY) return SV_EMPTY;
    if (UNLIKELY(n >= LH(st) >> 32) && (st = ln_roomier(vm, o, st, n, 8u, CELL_DOUBLE_ARRAY)) == 0) return SV_EMPTY;
    if (ln_f64(cage, v, &d)) LW(st + 16u + n * 8u) = f64_to_u64(d);
    else {
        if (n != 0 || !ln_young(vm, st)) return SV_EMPTY;
        uint32_t cap = (uint32_t)(LH(st) >> 32) * 2u;
        LH(st) = CELL_SV_ARRAY | ((uint64_t)cap << 32);
        for (uint32_t i = 1; i < cap; i++) LF(st + OFF_SVA_SLOTS + i * 4u) = SV_EMPTY;
        LF(st + OFF_SVA_SLOTS) = v;
        h |= 1u << 16;
    }
    LF(st + OFF_SVA_LEN) = n + 1u;
    LH(o) = h + (UINT64_C(1) << 32);
    return SMI(n + 1u);
}
/* Append a number that needs a box to a new array of a few numbers, which from now on holds them without boxes. */
LN_LEAF_STORE uint32_t ln_extend_double(uint32_t o, uint32_t v) {
    LN_VM;
    uint32_t n = (uint32_t)(LH(o) >> 32), st = LF(o + OFF_ARR_STORAGE);
    double d[9];
    for (uint32_t i = 0; i < n; i++) if (!ln_f64(cage, LF(st + OFF_SVA_SLOTS + i * 4u), &d[i])) return SV_EMPTY;
    (void)ln_f64(cage, v, &d[n]);
    for (uint32_t i = 0; i <= n; i++) LW(st + 16u + i * 8u) = f64_to_u64(d[i]);
    LW(st) = CELL_DOUBLE_ARRAY | (LH(st) >> 33 << 32);
    LF(st + OFF_SVA_LEN) = n + 1u;
    LH(o) = CELL_ARRAY | (LH(o) & 0xff00u) | ((uint64_t)(n + 1u) << 32);
    return SMI(n + 1u);
}
/* Append to an array without properties: its new length. */
LN_LEAF_STORE uint32_t ln_extend_far(uint32_t o, uint32_t v) {
    LN_VM;
    uint64_t h = LH(o);
    uint32_t n = (uint32_t)(h >> 32), st = LF(o + OFF_ARR_STORAGE), to;
    if (UNLIKELY(n >= (1u << 28) - 256u)) return SV_EMPTY;
    if (UNLIKELY((h & (UINT64_C(0xffff00ff) | FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS)) != (CELL_ARRAY | (1u << 16)))) return ln_extend_numbers(o, v);
    if (TAG(v) == STAG_BOXED_DOUBLE && n <= 8u && n < LH(st) >> 33 && ln_young(vm, st) && (to = ln_extend_double(o, v)) != SV_EMPTY) return to;
    if (n >= LH(st) >> 32) { if ((st = ln_roomier(vm, o, st, n, 4u, CELL_SV_ARRAY)) == 0) return SV_EMPTY; }
    else if (UNLIKELY(!ln_takes(vm, st, LH(st), v))) return SV_EMPTY;
    LF(st + OFF_SVA_SLOTS + n * 4u) = v;
    LF(st + OFF_SVA_LEN) = n + 1u;
    LH(o) = h + (UINT64_C(1) << 32);
    return SMI(n + 1u);
}
/* The same for a packed one with room, which can have at most 2^27 elements. */
LN_IN uint32_t ln_extend(VmState *vm, uint32_t o, uint32_t v) {
    uint8_t *cage = LN_CAGE;
    uint64_t h = LH(o);
    uint32_t n = (uint32_t)(h >> 32), st = LF(o + OFF_ARR_STORAGE);
    if (UNLIKELY((h & (UINT64_C(0xf8000000ffff00ff) | FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS)) != (CELL_ARRAY | (1u << 16))) || UNLIKELY(n >= LH(st) >> 32)
        || UNLIKELY(TAG(v) == STAG_BOXED_DOUBLE) || UNLIKELY(!ln_takes(vm, st, LH(st), v))) return ln_extend_far(o, v);
    LF(st + OFF_SVA_SLOTS + n * 4u) = v;
    LF(st + OFF_SVA_LEN) = n + 1u;
    LH(o) = h + (UINT64_C(1) << 32);
    return SMI(n + 1u);
}
/* The next element of an array literal. */
LN_LEAF_STORE uint32_t lq_extend(uint32_t o, uint32_t v) {
    LN_VM;
    return LIKELY(LF(o + OFF_ARR_PROPS) == 0) ? ln_extend(vm, o, v) : SV_EMPTY;
}
/* The store to an inline slot that an entry for a string key tells, else 0. A definition takes an own property only when
 * the bits in `sure` say that it can. */
LN_IN int ln_store_told(VmState *vm, uint32_t o, uint64_t h, uint32_t v, uint64_t what, uint32_t sure) {
    uint8_t *cage = LN_CAGE;
    uint32_t kind = (uint32_t)what >> 24, slot = (uint32_t)what & 0x7fffffu;
    if (UNLIKELY(slot >= (uint32_t)h >> 16) || UNLIKELY(!ln_takes(vm, o, h, v))) return 0;
    if (LIKELY(kind == PIC_OWN_INLINE) && LIKELY(((uint32_t)what & sure) == sure)) { LF(o + OFF_OBJ_SLOTS + slot * 4u) = v; return 1; }
    if (kind != PIC_ADD_INLINE) return 0;
    LH(o) = (uint32_t)h | what >> 32 << 32;
    LF(o + OFF_OBJ_SLOTS + slot * 4u) = v;
    return 2;
}
/* The same for any slot. */
LN_IN int ln_store_far(VmState *vm, uint32_t o, uint32_t v, const LWide *e, uint32_t sure) {
    const uint8_t *cage = LN_CAGE;
    if (e == NULL) return 0;
    uint32_t what = (uint32_t)e[1].v, kind = what >> 24, adds = kind == PIC_ADD_INLINE || kind == PIC_ADD_OVERFLOW;
    if (!adds && (kind != PIC_OWN_INLINE || (what & sure) != sure)) return 0;
    const LPut p = { 0, ln_offset(what & 0x7fffffu, (uint32_t)LH(o) >> 16), adds ? (uint32_t)(e[1].v >> 32) : 0 };
    return ln_poke_at(vm, o, v, &p);
}
/* An index key of a plain object. */
LN_LEAF_STORE int ln_set_index(uint32_t o, uint32_t k, uint32_t v) {
    LN_VM;
    return ln_store_far(vm, o, v, (const LWide *)(const void *)inline_by_val_lookup_raw_2way(vm->by_val_put, (uint32_t)(LH(o) >> 32), 0x80000000u | k >> 3), 0);
}
#define LN_STORE_NAMED(name, sure) \
    LN_LEAF_STORE int name##_third(uint32_t o, uint32_t k, uint32_t v) { \
        LN_VM; \
        return ln_store_far(vm, o, v, ln_third(vm->by_val_put, LH(o), k), sure); \
    } \
    LN_LEAF_STORE int name##_second(uint32_t o, uint32_t k, uint32_t v) { \
        LN_VM; \
        const LWide *e = ln_second(cage, vm->by_val_put, LH(o), k); \
        int done = e != NULL ? ln_store_told(vm, o, LH(o), v, e[1].v, sure) : 0; \
        return LIKELY(done != 0) ? done : name##_third(o, k, v); \
    } \
    /* `o` is a plain object that takes stores, and `k` a string. */ \
    LN_IN int name##_first(VmState *vm, uint32_t o, uint32_t k, uint32_t v) { \
        const uint8_t *cage = LN_CAGE; \
        const LWide *e = ln_first(cage, vm->by_val_put, LH(o), k); \
        int done = LIKELY(e->v == LN_WHO(LH(o), k)) ? ln_store_told(vm, o, LH(o), v, e[1].v, sure) : 0; \
        return LIKELY(done != 0) ? done : name##_second(o, k, v); \
    }
LN_STORE_NAMED(ln_set_name, 0u)
LN_STORE_NAMED(ln_define_name, 0x800000u)
LN_LEAF_STORE int ln_set_symbol(uint32_t o, uint32_t k, uint32_t v) {
    LN_VM;
    uint64_t h = LH(o);
    uint32_t shape = (uint32_t)(h >> 32), name = (k >> 4) | 0x80000000u;
    const MegaGetEntry *m = LN_SYMBOL(vm->mega_put, 1023u, shape, name);
    uint32_t kind = m->kind_epoch & 0xffu, adds = kind == PIC_ADD_INLINE || kind == PIC_ADD_OVERFLOW;
    if ((h & (0xffu | FLAG_FROZEN)) != CELL_OBJECT || m->shape_id != shape || m->mod_key != name || (k & 8u)) return 0;
    if (adds ? (m->kind_epoch >> 8) != (vm->proto_epoch & 0xffffffu) : kind != PIC_OWN_INLINE && kind != PIC_OWN_OVERFLOW) return 0;
    const LPut p = { 0, ln_offset(kind == PIC_OWN_OVERFLOW ? m->slot + m->aux_u32 : m->slot, (uint32_t)h >> 16), adds ? m->aux_u32 : 0 };
    return ln_poke_at(vm, o, v, &p);
}
LN_LEAF_STORE int ln_set_number(uint32_t o, uint32_t k, uint32_t v) {
    LN_VM;
    double d;
    return ln_f64(cage, v, &d) && ln_put_number(o, k, d);
}
LN_LEAF_STORE int ln_set_view(uint32_t o, uint32_t k, uint32_t v) {
    LN_VM;
    uint32_t kind, w = v >> 3;
    uint8_t *p = ln_view(vm, o, LH(o), k >> 3, &kind, 1);
    if (UNLIKELY(p == NULL) || UNLIKELY(kind > 6u) || kind == 2u || UNLIKELY(TAG(v) != STAG_SMI)) return ln_set_number(o, k, v);
    if (kind < 2u) *p = (uint8_t)w;
    else if (kind < 5u) memcpy(p, &w, 2);
    else { w = (uint32_t)((int32_t)v >> 3); memcpy(p, &w, 4); }
    return 1;
}
/* The element behind the last one, or the next one of an array that was made with its length. The runtime looks at longer
 * ones of those for numbers. */
LN_LEAF_STORE int ln_set_next(uint32_t o, uint32_t k, uint32_t v) {
    LN_VM;
    uint64_t h = LH(o);
    uint32_t i = k >> 3, n = (uint32_t)(h >> 32), st = LF(o + OFF_ARR_STORAGE);
    if (UNLIKELY(i >= LH(st) >> 32) || UNLIKELY(i != LF(st + OFF_SVA_LEN)) || UNLIKELY(!ln_clean(vm, o)) || UNLIKELY(LF(o + OFF_ARR_PROPS) != 0)
        || UNLIKELY(!((uint32_t)h >> 16 == 1u ? i == n : i < n && i < 255u)) || UNLIKELY(!ln_takes(vm, st, LH(st), v))) return 0;
    LF(st + OFF_SVA_SLOTS + i * 4u) = v;
    LF(st + OFF_SVA_LEN) = i + 1u;
    if (i == n) LH(o) = h + (UINT64_C(1) << 32);
    return 1;
}
/* A store under any key that needs no call: 0 is nothing, 1 is done, 2 has changed the shape. */
LN_LEAF_STORE int lq_set(uint32_t o, uint32_t k, uint32_t v) {
    LN_VM;
    if (UNLIKELY(TAG(o) != 0)) return 0;
    uint64_t h = LH(o);
    if (LIKELY((k & 0x80000007u) == STAG_SMI)) {
        if ((uint8_t)h == CELL_TYPED_ARRAY) return ln_set_view(o, k, v);
        if (UNLIKELY(((uint32_t)h & (0xffffu & ~(uint32_t)FLAG_REMEMBERED)) != CELL_ARRAY)) return (h & (0xffu | FLAG_FROZEN)) == CELL_OBJECT ? ln_set_index(o, k, v) : 0;
        if (UNLIKELY(((uint32_t)h >> 16) - 1u >= 2u)) return ln_set_number(o, k, v);
        /* Free room holds SV_EMPTY, and the cell 0, which stands for no storage, has none. */
        uint32_t i = k >> 3, st = LF(o + OFF_ARR_STORAGE);
        uint64_t sh = LH(st);
        if (UNLIKELY(i >= sh >> 32) || UNLIKELY(i >= h >> 32) || UNLIKELY(LF(st + OFF_SVA_SLOTS + i * 4u) == SV_EMPTY)) return ln_set_next(o, k, v);
        if (UNLIKELY(!ln_takes(vm, st, sh, v))) return 0;
        LF(st + OFF_SVA_SLOTS + i * 4u) = v;
        return 1;
    }
    if (LIKELY(TAG(k) == STAG_STRING) && LIKELY((h & (0xffu | FLAG_FROZEN)) == CELL_OBJECT)) return ln_set_name_first(vm, o, k, v);
    return TAG(k) == STAG_SYM_OR_CAP ? ln_set_symbol(o, k, v) : 0;
}
/* Let the collector hear of what a store of `v` to `o` changes. */
LN_IN void ln_announce(VmState *vm, uint32_t o, uint32_t v) {
    const uint8_t *cage = LN_CAGE;
    uint32_t kind = TAG(o) == 0 ? (uint8_t)LH(o) : 0, st = kind == CELL_ARRAY ? LF(o + OFF_ARR_STORAGE) : kind == CELL_OBJECT ? LF(o + OFF_OBJ_OVERFLOW) : 0;
    if (st != 0 || !ln_settled(vm, v)) ln_remember(vm, o);
    if (st != 0 && !ln_settled(vm, v)) ln_remember(vm, st);
}
/* Define an ordinary data property of a plain object, with the results of `lq_set`. */
LN_LEAF_STORE int lq_define(uint32_t o, uint32_t k, uint32_t v) {
    LN_VM;
    return LIKELY(TAG(k) == STAG_STRING) && LIKELY(TAG(o) == 0) && LIKELY((LH(o) & (0xffu | FLAG_FROZEN | FLAG_OBJ_NON_CONFIG)) == CELL_OBJECT) ? ln_define_name_first(vm, o, k, v) : 0;
}
LN_NI uint32_t ln_pbv_slow(LRoot *top, uint32_t o, uint32_t k, uint32_t v) {
    LN_VM;
    ENTER();
    uint64_t ov = UNP(o), kv = UNP(k), vv = UNP(v);
    if (ibex_aot_compact_put_by_val(vm, cage, ov, kv, vv)) return SV_UNDEFINED;
    (void)ibex_slow_put_by_val(vm, ov, kv, vv);
    return ln_ret(vm, ETAG_UNDEFINED);
}
LN_COLD uint32_t ln_pbv(LRoot *top, uint32_t o, uint32_t k, uint32_t v) {
    LN_VM;
    ln_announce(vm, o, v);
    return lq_set(o, k, v) ? SV_UNDEFINED : ln_pbv_slow(top, o, k, v);
}
LN_NI uint32_t ln_push_slow(LRoot *top, uint32_t o, uint32_t v) {
    LN_VM;
    ENTER();
    if (ibex_aot_try_array_push(vm, cage, UNP(o), UNP(v))) return SV_UNDEFINED;
    (void)ibex_slow_array_push(vm, UNP(o), UNP(v));
    return ln_ret(vm, ETAG_UNDEFINED);
}
LN_COLD uint32_t ln_push(LRoot *top, uint32_t o, uint32_t v) {
    LN_VM;
    ln_announce(vm, o, v);
    return lq_extend(o, v) != SV_EMPTY ? SV_UNDEFINED : ln_push_slow(top, o, v);
}
LN_IN uint32_t ln_len(const uint8_t *cage, uint32_t o) {
    uint64_t h;
    /* One test tells that it is an array and that its length is a small integer. No kind of elements reaches bit 29. */
    if (LIKELY(TAG(o) == 0)) return LIKELY(((h = LH(o)) & UINT64_C(0xf0000000000000ff)) == CELL_ARRAY) ? (uint32_t)(h >> 29) | STAG_SMI : SV_EMPTY;
    return LIKELY(TAG(o) == STAG_STRING) && LIKELY((h = LH(o - STAG_STRING)) >> 60 == 0) ? SMI(h >> 32) : SV_EMPTY;
}
/* `o.length = v` for an array that does not grow. */
LN_LEAF_STORE int lq_set_length(uint32_t o, uint32_t v) {
    LN_VM;
    if (UNLIKELY(TAG(o) != 0) || UNLIKELY((v & 0x80000007u) != STAG_SMI)) return 0;
    uint64_t h = LH(o);
    uint32_t n = v >> 3, kind = (uint32_t)h >> 16;
    if (UNLIKELY((h & (0xffu | FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY) || UNLIKELY(kind > 1u) || UNLIKELY(LF(o + OFF_ARR_PROPS) != 0) || UNLIKELY(n > h >> 32)) return 0;
    uint32_t st = LF(o + OFF_ARR_STORAGE), len = st != 0 ? LF(st + OFF_SVA_LEN) : 0;
    if (n < len) {
        if (UNLIKELY(kind != 0 && len - n > 64u)) return 0;
        /* Free room holds no values. */
        for (uint32_t i = kind != 0 ? n : len; i < len; i++) { LF(st + OFF_SVA_SLOTS + i * 4u) = SV_EMPTY; __asm__("" : : : "memory"); }
        LF(st + OFF_SVA_LEN) = n;
    }
    LH(o) = (uint32_t)h | ((uint64_t)n << 32);
    return 1;
}
LN_NI uint32_t ln_len_far(LRoot *top, uint32_t o) {
    LN_VM;
    if (LN_LENGTH != UINT32_MAX && TAG(o) == 0) {
        uint64_t tag = ln_tag(ln_key(vm, o), LN_LENGTH);
        uint32_t get = ln_getter(cage, o, tag), v = ln_read(vm, o, tag);
        if (v != SV_EMPTY) return v;
        if (get == SV_UNDEFINED) return get;
        if (ln_calls(cage, get, CELL_CLOSURE)) return ln_access(top, get, o, SV_UNDEFINED, 0);
    }
    if (LN_PROXY(o)) return ln_proxy_get(top, o, SV_UNDEFINED, -2);
    ENTER();
    uint64_t r, getter = 0, key = ln_key(vm, o);
    if (ibex_aot_get_length(vm, cage, UNP(o), &r)) return ln_pack(vm, r);
    if (LN_LENGTH != UINT32_MAX) {
        Pic4 pic = { 0 };
        r = ibex_slow_get_by_id_dispatch(vm, UNP(o), LN_LENGTH, &pic, &getter);
        if (vm->status == DISPATCH_OK) ln_share(LN_LENGTH, key, &pic);
    } else r = ibex_slow_get_length_dispatch(vm, UNP(o), &getter);
    if (getter != 0 && vm->status == DISPATCH_OK) return ln_call_wide(getter, UNP(o), NULL, 0);
    return ln_ret(vm, r);
}
LN_COLD uint32_t ln_len_slow(LRoot *top, uint32_t o) {
    LN_VM;
    uint32_t get = 0;
    LFn f = LN_LENGTH != UINT32_MAX ? ln_quick_getter(vm, top, o, LN_LENGTH, &get) : NULL;
    return LIKELY(f != NULL) ? f(top, get, o, SV_UNDEFINED, SV_UNDEFINED, SV_UNDEFINED, SV_UNDEFINED) : ln_len_far(top, o);
}

/* Allocation: 0 means the nursery is full. */
LN_IN uint32_t ln_bump(VmState *vm, uint32_t size) {
    uint32_t p = vm->nursery_ptr;
    if (LN_STRESS && vm->gc_stress) return 0;
    if (UNLIKELY(p + size > vm->nursery_end)) return 0;
    vm->nursery_ptr = p + size;
    return p;
}

/* A packed array with the values at `src`, in space of `LN_ARRAY_SIZE(cap)` from `ln_bump`. */
#define LN_ARRAY_CAP(n) (((n) < 4u ? 4u : (n) + 1u) & ~1u)
#define LN_ARRAY_SIZE(cap) (40u + (cap) * 4u)
/* Copy `n` values. The compiler would make a call of it. */
LN_IN void ln_copy_values(uint8_t *dst, const void *from, uint32_t n) {
    const uint8_t *src = from;
    for (; n >= 4u; n -= 4u, dst += 16, src += 16) { memcpy(dst, src, 16); __asm__("" : : : "memory"); }
    for (; n != 0; n--, dst += 4, src += 4) memcpy(dst, src, 4);
}
/* The cell of an array with the elements in the cell `st`, in space for it at `arr`. */
LN_IN uint32_t ln_array_cell(VmState *vm, uint32_t arr, uint32_t st, uint32_t n, uint32_t kind) {
    uint8_t *cage = LN_CAGE;
    LH(arr) = CELL_ARRAY | ((uint64_t)kind << 16) | ((uint64_t)n << 32);
    LW(arr + 8u) = vm->array_proto | ((uint64_t)st << 32);
    LW(arr + 16u) = (uint64_t)vm->empty_shape_id << 32;
    return arr;
}
LN_IN uint32_t ln_make_array(VmState *vm, uint32_t p, const uint32_t *src, uint32_t n, uint32_t cap) {
    uint8_t *cage = LN_CAGE;
    LH(p) = CELL_SV_ARRAY | ((uint64_t)cap << 32); LW(p + 8u) = n;
    ln_copy_values(cage + p + OFF_SVA_SLOTS, src, n);
    for (uint32_t i = n; i < cap; i++) LF(p + OFF_SVA_SLOTS + i * 4u) = SV_EMPTY;
    return ln_array_cell(vm, p + 16u + cap * 4u, p, n, 1u);
}
/* Does an array without own properties copy itself to plain arrays? */
LN_IN int ln_species(const VmState *vm) {
    const uint8_t *cage = LN_CAGE, *proto = cage + vm->array_proto;
    uint64_t ctor;
    return vm->array_ctor_slot < 256u && inline_read_own_slot(cage, proto, rd_u32(proto) >> 16, vm->array_ctor_slot, &ctor) && ctor == (PTAG_OBJECT | (uint64_t)vm->array_ctor);
}

/* The prototype of an object that keeps it in a field and has one. */
LN_IN uint32_t ln_proto(const uint8_t *cage, uint32_t o) {
    uint32_t kind = TAG(o) == 0 ? (uint8_t)LH(o) : 0, proto = kind == CELL_OBJECT ? LF(o + OFF_OBJ_PROTO) : kind == CELL_CLOSURE ? LF(o + 8u) : 0;
    return proto != 0 ? proto : SV_EMPTY;
}
/* The own keys of a plain object, when they are known for its shape. */
static uint32_t ln_flat_shape[256];
LN_IN uint64_t ln_flat_hdr(VmState *vm, uint32_t o) {
    const uint8_t *cage = LN_CAGE;
    uint64_t h = LH(o);
    uint32_t shape = (uint32_t)(h >> 32), idx = shape & 255u;
    if (UNLIKELY(shape == 0)) return 0;
    if (LIKELY(ln_flat_shape[idx] == shape)) return h;
    const ForInCacheEntry *e = &vm->for_in_cache[idx];
    if (e->shape_id != shape || e->count > ((uint32_t)h >> 16)) return 0;
    for (uint32_t j = 0; j < e->count; j++) {
        const LWide *b = ln_second(cage, vm->by_val_get, h, e->keys[j]);
        if (b == NULL || (uint32_t)b[1].v != (((uint32_t)PIC_OWN_INLINE << 24) | j)) return 0;
    }
    ln_flat_shape[idx] = shape;
    return h;
}
LN_IN uint32_t ln_keys(VmState *vm, uint32_t o) {
    const uint8_t *cage = LN_CAGE;
    uint32_t shape = (uint32_t)(LH(o) >> 32), p;
    const ForInCacheEntry *e = &vm->for_in_cache[shape & 255u];
    if (e->shape_id != shape || (p = ln_bump(vm, LN_ARRAY_SIZE(LN_ARRAY_CAP(e->count)))) == 0) return SV_EMPTY;
    return ln_make_array(vm, p, e->keys, e->count, LN_ARRAY_CAP(e->count));
}

/* Arithmetic. */
/* The generated code only makes small integers there. */
LN_IN void ln_is_small(uint32_t v) {
    if (LN_STRESS && TAG(v) != STAG_SMI) __builtin_trap();
    if (TAG(v) != STAG_SMI) __builtin_unreachable();
}
#define SMI2(a, b) (((((a) ^ STAG_SMI) | ((b) ^ STAG_SMI)) & 7u) == 0)
/* Copy `n` bytes to the start of `room` free ones. A short piece takes one store whatever its length, so
 * 16 bytes must be readable at `src`. */
LN_IN void ln_put_text(uint8_t *dst, const uint8_t *src, uint32_t n, uint32_t room) {
    if (LIKELY(n <= 16u && room >= 16u)) memcpy(dst, src, 16);
    else ibex_append_bytes(dst, src, n);
}
LN_IN void ln_widen(uint8_t *dst, const uint8_t *src, uint32_t n) {
    for (uint32_t i = 0; i < n; i++) { uint16_t c = src[i]; memcpy(dst + i * 2u, &c, 2); }
}
/* A short one-byte piece after another one, or at the end of the string that grows in its own buffer. */
LN_IN uint32_t ln_concat_bytes(VmState *vm, uint32_t a, const uint8_t *src, uint32_t n) {
    uint8_t *cage = LN_CAGE;
    uint32_t ma = (uint32_t)LH(a), m = (uint32_t)(LH(a) >> 32), p;
    if ((ma & (0xffu | FLAG_TWO_BYTE)) == CELL_STRING_INLINE) {
        if (n + m > 256u || (p = ln_bump(vm, (OFF_STR_INLINE_DATA + n + m + 7u) & ~7u)) == 0) return SV_EMPTY;
        LH(p) = CELL_STRING_INLINE | ((uint64_t)(n + m) << 32); LW(p + 8u) = (uint64_t)(n + m) << 32;
        uint32_t at = p + OFF_STR_INLINE_DATA + m;
        ibex_append_bytes(cage + p + OFF_STR_INLINE_DATA, cage + a + OFF_STR_INLINE_DATA, m);
        ln_put_text(cage + at, src, n, vm->nursery_end - at);
        return p | STAG_STRING;
    }
    uint32_t used = vm->str_append_used, wide = (ma & FLAG_TWO_BYTE) != 0;
    if ((ma & (0xffu | FLAG_EXTERNAL | FLAG_COW | FLAG_HOST_ARENA)) != (CELL_STRING_EXT | FLAG_EXTERNAL) || vm->str_append_base == NULL
        || LF(a + OFF_STR_EXT_EXT_ID) != vm->str_append_ext_id || LF(a + OFF_STR_EXT_EPT) != vm->str_append_ept_handle || LF(a + OFF_STR_EXT_BYTE_LEN) != used
        || m << wide != used || used > vm->str_append_cap || n > (vm->str_append_cap - used) >> wide || used + (n << wide) > 0x3fffffffu || (p = ln_bump(vm, 32u)) == 0) return SV_EMPTY;
    if (!wide) ln_put_text(vm->str_append_base + used, src, n, vm->str_append_cap - used);
    else ln_widen(vm->str_append_base + used, src, n);
    vm->str_append_used = used += n << wide;
    LH(p) = CELL_STRING_EXT | FLAG_EXTERNAL | (ma & FLAG_TWO_BYTE) | ((uint64_t)(m + n) << 32);
    LW(p + 8u) = (uint64_t)vm->str_append_ext_id << 32; LW(p + 16u) = vm->str_append_ept_handle; LW(p + 24u) = used;
    return p | STAG_STRING;
}
LN_IN uint32_t ln_concat(VmState *vm, uint32_t a, uint32_t b) {
    const uint8_t *cage = LN_CAGE;
    a -= STAG_STRING; b -= STAG_STRING;
    if (LH(a) >> 32 == 0) return b | STAG_STRING;
    if (LH(b) >> 32 == 0) return a | STAG_STRING;
    if ((LH(b) & (0xffu | FLAG_TWO_BYTE)) != CELL_STRING_INLINE || b > vm->cage_size - 32u) return SV_EMPTY;
    return ln_concat_bytes(vm, a, cage + b + OFF_STR_INLINE_DATA, (uint32_t)(LH(b) >> 32));
}
/* A string and up to eight digits, in one store that the copy can read back at once. */
LN_IN uint32_t ln_concat_int(VmState *vm, uint32_t a, uint32_t i) {
    const uint8_t *cage = LN_CAGE;
    uint64_t digits = 0;
    uint32_t n = 0;
    a -= STAG_STRING;
    if (i > 99999999u) return SV_EMPTY;
    if (i < 10u && LH(a) >> 32 == 0 && vm->ascii_chars['0' + i] != 0) return vm->ascii_chars['0' + i] | STAG_STRING;
    do { digits = digits << 8 | ('0' + i % 10u); i /= 10u; n++; } while (i != 0);
    uint64_t text[2] = { digits, 0 };
    return ln_concat_bytes(vm, a, (const uint8_t *)text, n);
}
/* The operands as doubles, unless one is no number. */
LN_IN int ln_f64(const uint8_t *cage, uint32_t v, double *out) {
    if (TAG(v) == STAG_SMI) { *out = (double)((int32_t)v >> 3); return 1; }
    if (TAG(v) != STAG_BOXED_DOUBLE) return 0;
    *out = u64_to_f64(LW(v - STAG_BOXED_DOUBLE + 8u)); return 1;
}
LN_COLD uint32_t ln_box(LRoot *top, double r) { LN_VM; ENTER(); return ln_pack(vm, f64_to_u64(r)); }
/* SV_EMPTY when the nursery is full. */
LN_IN uint32_t ln_small(VmState *vm, double r) {
#if IBEX_HAVE_JSCVT
    int32_t i;
    uint32_t exact;
    __asm__("fjcvtzs %w0, %d2\n\tcset %w1, eq" : "=r"(i), "=r"(exact) : "w"(r) : "cc");
    if (LIKELY(exact && ((uint32_t)i + 268435456u) <= 536870911u)) return SMI(i);
#else
    if (LIKELY(r >= -268435456.0 && r <= 268435455.0)) {
        int32_t i = (int32_t)r;
        if (LIKELY((double)i == r && (i != 0 || !__builtin_signbit(r)))) return SMI(i);
    }
#endif
    uint32_t p = ln_bump(vm, SIZE_BOXED_DOUBLE_CELL);
    if (UNLIKELY(p == 0)) return SV_EMPTY;
    uint8_t *cage = LN_CAGE;
    LH(p) = CELL_BOXED_DOUBLE;
    if (UNLIKELY(r != r)) LW(p + OFF_BD_VALUE) = UINT64_C(0x7ff8000000000000);
    else memcpy(cage + p + OFF_BD_VALUE, &r, 8);
    return p | STAG_BOXED_DOUBLE;
}
LN_IN uint32_t ln_num(VmState *vm, LRoot *top, double r) {
    uint32_t v = ln_small(vm, r);
    return LIKELY(v != SV_EMPTY) ? v : ln_box(top, r);
}
/* The same for a number that can be in `d` instead, when `v` is SV_EMPTY. */
LN_IN int ln_number(const uint8_t *cage, uint32_t v, double d, double *out) {
    if (v == SV_EMPTY) { *out = d; return 1; }
    return ln_f64(cage, v, out);
}
/* The operands as 32-bit integers, for numbers outside the SmallInt range. */
LN_LEAF int64_t ln_i32_box(uint32_t v) {
    LN_VM;
    if (UNLIKELY(TAG(v) != STAG_BOXED_DOUBLE)) return INT64_MIN;
    return (int64_t)js_to_i32(u64_to_f64(LW((v & ~7u) + 8u)));
}
LN_IN int ln_i32(const uint8_t *cage, uint32_t v, int32_t *out) {
    (void)cage;
    if (LIKELY(TAG(v) == STAG_SMI)) { *out = (int32_t)v >> 3; return 1; }
    int64_t x = ln_i32_box(v);
    if (UNLIKELY(x == INT64_MIN)) return 0;
    *out = (int32_t)x; return 1;
}
/* SV_EMPTY when the number needs a box and the nursery is full. */
LN_IN uint32_t ln_int(VmState *vm, int32_t r) {
    if (LIKELY((uint32_t)r + (1u << 28) < (1u << 29))) return SMI(r);
    uint32_t p = ln_bump(vm, SIZE_BOXED_DOUBLE_CELL);
    if (UNLIKELY(p == 0)) return SV_EMPTY;
    uint8_t *cage = LN_CAGE;
    double d = (double)r;
    LH(p) = CELL_BOXED_DOUBLE;
    memcpy(cage + p + OFF_BD_VALUE, &d, 8);
    return p | STAG_BOXED_DOUBLE;
}
LN_LEAF_STORE uint32_t ln_add_far(uint32_t a, uint32_t b) {
    LN_VM;
    double x, y;
    if (TAG(a) == STAG_STRING) return TAG(b) == STAG_STRING ? ln_concat(vm, a, b) : (b & 0x80000007u) == STAG_SMI ? ln_concat_int(vm, a, b >> 3) : SV_EMPTY;
    return ln_f64(cage, a, &x) && ln_f64(cage, b, &y) ? ln_small(vm, x + y) : SV_EMPTY;
}
/* `a` with up to eight digits behind it. */
LN_LEAF_STORE uint32_t ln_add_int(uint32_t a, uint32_t b) {
    LN_VM;
    uint32_t s = a - STAG_STRING, i = b >> 3, n = 0, p = vm->nursery_ptr, m = (uint32_t)(LH(s) >> 32);
    uint64_t digits = 0;
    if (UNLIKELY((LH(s) & (0xffu | FLAG_TWO_BYTE)) != CELL_STRING_INLINE) || UNLIKELY(m - 1u >= 64u) || UNLIKELY(i > 99999999u) || UNLIKELY(s > vm->cage_size - 80u)
        || UNLIKELY(p + 128u > vm->nursery_end) || (LN_STRESS && vm->gc_stress)) return ln_add_far(a, b);
    do { digits = digits << 8 | ('0' + i % 10u); i /= 10u; n++; } while (i != 0);
    memcpy(cage + p + OFF_STR_INLINE_DATA, cage + s + OFF_STR_INLINE_DATA, 64);
    memcpy(cage + p + OFF_STR_INLINE_DATA + m, &digits, 8);
    LH(p) = CELL_STRING_INLINE | ((uint64_t)(m + n) << 32); LW(p + 8u) = (uint64_t)(m + n) << 32;
    vm->nursery_ptr = p + ((OFF_STR_INLINE_DATA + m + n + 7u) & ~7u);
    return p | STAG_STRING;
}
/* `a + b` for strings and numbers, unless that needs a call. First a short one-byte string behind another one, or
 * behind the string that grows in its own buffer. */
LN_LEAF_STORE uint32_t lq_add(uint32_t a, uint32_t b) {
    LN_VM;
    uint32_t s = a - STAG_STRING, t = b - STAG_STRING, p = vm->nursery_ptr;
    if (UNLIKELY(TAG(s | t) != 0)) return TAG(s) == 0 && LIKELY((b & 0x80000007u) == STAG_SMI) ? ln_add_int(a, b) : ln_add_far(a, b);
    uint64_t hs = LH(s), ht = LH(t);
    uint32_t m = (uint32_t)(hs >> 32), n = (uint32_t)(ht >> 32);
    if (UNLIKELY((ht & (0xffu | FLAG_TWO_BYTE)) != CELL_STRING_INLINE) || UNLIKELY(n - 1u >= 32u) || UNLIKELY(t > vm->cage_size - 48u) || UNLIKELY(p + 128u > vm->nursery_end)
        || (LN_STRESS && vm->gc_stress)) return ln_add_far(a, b);
    if ((hs & (0xffu | FLAG_TWO_BYTE)) != CELL_STRING_INLINE) {
        uint32_t used = vm->str_append_used, id = vm->str_append_ext_id, handle = vm->str_append_ept_handle;
        if (UNLIKELY(hs != (CELL_STRING_EXT | FLAG_EXTERNAL | (uint64_t)used << 32)) || UNLIKELY(LF(s + OFF_STR_EXT_EXT_ID) != id) || UNLIKELY(LF(s + OFF_STR_EXT_EPT) != handle)
            || UNLIKELY(used >= 0x3fffff00u) || UNLIKELY(used + 32u > vm->str_append_cap)) return ln_add_far(a, b);
        memcpy(vm->str_append_base + used, cage + t + OFF_STR_INLINE_DATA, 32);
        used += n;
        vm->str_append_used = used; vm->nursery_ptr = p + 32u;
        LH(p) = CELL_STRING_EXT | FLAG_EXTERNAL | ((uint64_t)used << 32);
        LW(p + 8u) = (uint64_t)id << 32; LW(p + 16u) = handle; LW(p + 24u) = used;
        return p | STAG_STRING;
    }
    if (UNLIKELY(m - 1u >= 64u) || UNLIKELY(s > vm->cage_size - 80u)) return ln_add_far(a, b);
    memcpy(cage + p + OFF_STR_INLINE_DATA, cage + s + OFF_STR_INLINE_DATA, 64);
    memcpy(cage + p + OFF_STR_INLINE_DATA + m, cage + t + OFF_STR_INLINE_DATA, 32);
    LH(p) = CELL_STRING_INLINE | ((uint64_t)(m + n) << 32); LW(p + 8u) = (uint64_t)(m + n) << 32;
    vm->nursery_ptr = p + ((OFF_STR_INLINE_DATA + m + n + 7u) & ~7u);
    return p | STAG_STRING;
}
LN_COLD uint32_t ln_add_slow(LRoot *top, uint32_t a, uint32_t b) {
    LN_VM;
    ENTER();
    uint64_t x = UNP(a), y = UNP(b), r;
    if (x < FIRST_TAG_BITS && y < FIRST_TAG_BITS) return ln_pack(vm, f64_to_u64(u64_to_f64(x) + u64_to_f64(y)));
    if (ibex_aot_try_add(vm, cage, x, y, &r)) return ln_pack(vm, r);
    return ln_ret(vm, ibex_slow_add(vm, x, y));
}
/* `op` of two numbers in the order of `ln_binop_slow`, unless that needs a call. */
LN_LEAF_STORE uint32_t lq_binop(uint32_t op, uint32_t a, uint32_t b) {
    LN_VM;
    double p, q;
    int32_t x, y;
    if (op < 4u) return (LIKELY(ln_f64(cage, a, &p) && ln_f64(cage, b, &q)) || (inline_prim_to_f64(UNP(a), &p) && inline_prim_to_f64(UNP(b), &q))) ? ln_small(vm, op == 0 ? p + q : op == 1 ? p - q : op == 2 ? p * q : p / q) : SV_EMPTY;
    if (op == 4u || !ln_i32(cage, a, &x) || !ln_i32(cage, b, &y)) return SV_EMPTY;
    if (op == 10u) return ln_small(vm, (double)((uint32_t)x >> ((uint32_t)y & 31u)));
    return ln_int(vm, op == 5u ? x & y : op == 6u ? x | y : op == 7u ? x ^ y : op == 8u ? (int32_t)((uint32_t)x << ((uint32_t)y & 31u)) : x >> ((uint32_t)y & 31u));
}
/* `op` plus 16 has a constant `b` in the instruction. The interpreter then takes `a` for a number, never for a BigInt. */
LN_COLD uint32_t ln_binop(LRoot *top, uint32_t op, uint32_t a, uint32_t b) {
    LN_VM;
    ENTER();
    uint64_t x = UNP(a), y = UNP(b);
    double p, q, r;
    if (op >= 16u) {
        p = ibex_slow_to_number(vm, x); q = u64_to_f64(y); op -= 16u;
        if (UNLIKELY(vm->status != DISPATCH_OK)) return SV_EMPTY;
    } else if (!inline_prim_to_f64(x, &p) || !inline_prim_to_f64(y, &q)) return ln_ret(vm, ibex_slow_num_binop(vm, op, x, y));
    switch (op) {
    case 0: r = p + q; break;
    case 1: r = p - q; break;
    case 2: r = p * q; break;
    case 3: r = p / q; break;
    case 4: r = aot_fmod(p, q); break;
    case 5: r = (double)(js_to_i32(p) & js_to_i32(q)); break;
    case 6: r = (double)(js_to_i32(p) | js_to_i32(q)); break;
    case 7: r = (double)(js_to_i32(p) ^ js_to_i32(q)); break;
    case 8: r = (double)(int32_t)((uint32_t)js_to_i32(p) << ((uint32_t)js_to_i32(q) & 31u)); break;
    case 9: r = (double)(js_to_i32(p) >> ((uint32_t)js_to_i32(q) & 31u)); break;
    default: r = (double)((uint32_t)js_to_i32(p) >> ((uint32_t)js_to_i32(q) & 31u)); break;
    }
    return ln_pack(vm, f64_to_u64(r));
}
LN_COLD uint32_t ln_unop(LRoot *top, uint32_t op, uint32_t a) {
    LN_VM;
    ENTER();
    uint64_t x = UNP(a);
    if (x < FIRST_TAG_BITS) return ln_pack(vm, f64_to_u64(op == 0 ? -u64_to_f64(x) : (double)~js_to_i32(u64_to_f64(x))));
    return ln_ret(vm, ibex_slow_num_unop(vm, op, x));
}
LN_COLD uint32_t ln_incdec(LRoot *top, uint32_t a, int32_t delta) {
    LN_VM;
    ENTER();
    double d;
    if (inline_prim_to_f64(UNP(a), &d)) return ln_pack(vm, f64_to_u64(delta == 0 ? d : d + (double)delta)); /* `x++` keeps -0 */
    return ln_ret(vm, ibex_slow_inc_dec(vm, UNP(a), delta));
}
/* Results of the fast forms: SV_EMPTY means "take the slow call". */
LN_IN uint32_t ln_add(uint32_t a, uint32_t b) {
    int32_t r;
    if (LIKELY(SMI2(a, b)) && LIKELY(!__builtin_add_overflow((int32_t)a, (int32_t)(b - STAG_SMI), &r))) return (uint32_t)r;
    return SV_EMPTY;
}
LN_IN uint32_t ln_sub(uint32_t a, uint32_t b) {
    int32_t r;
    if (LIKELY(SMI2(a, b)) && LIKELY(!__builtin_sub_overflow((int32_t)a, (int32_t)(b - STAG_SMI), &r))) return (uint32_t)r;
    return SV_EMPTY;
}
LN_IN uint32_t ln_mul(uint32_t a, uint32_t b) {
    int32_t r;
    if (LIKELY(SMI2(a, b)) && LIKELY(!__builtin_mul_overflow((int32_t)a >> 3, (int32_t)(b - STAG_SMI), &r))
        && (LIKELY(r != 0) || LIKELY((int32_t)(a | b) >= 0))) return (uint32_t)r | STAG_SMI;
    return SV_EMPTY;
}
LN_IN uint32_t ln_mod(uint32_t a, uint32_t b) {
    return LIKELY(SMI2(a, b)) && LIKELY((int32_t)a >= 0) && LIKELY((int32_t)b > (int32_t)STAG_SMI) ? SMI((a >> 3) % (b >> 3)) : SV_EMPTY;
}
LN_IN uint32_t ln_and(uint32_t a, uint32_t b) { return LIKELY(SMI2(a, b)) ? a & b : SV_EMPTY; }
/* With a constant outside the SmallInt range. */
LN_LEAF_STORE uint32_t ln_mask_box(uint32_t a, int32_t n) {
    LN_VM;
    double d;
    return LIKELY(TAG(a) == STAG_BOXED_DOUBLE) && ln_f64(cage, a, &d) ? ln_int(vm, js_to_i32(d) & n) : SV_EMPTY;
}
LN_IN uint32_t ln_mask(VmState *vm, uint32_t a, int32_t n) {
    if (LIKELY(TAG(a) == STAG_SMI)) {
        if (__builtin_constant_p(n) && (uint32_t)n + (1u << 28) < (1u << 29)) return (a & ((uint32_t)n << 3)) | STAG_SMI;
        return ln_int(vm, ((int32_t)a >> 3) & n);
    }
    return ln_mask_box(a, n);
}
LN_COLD uint32_t ln_mask_slow(LRoot *top, uint32_t a, int32_t n) {
    top[0].v = a;
    uint32_t b = ln_box(top + 1, (double)n);
    if (UNLIKELY(b == SV_EMPTY)) return SV_EMPTY;
    return ln_binop(top, 5u, top[0].v, b);
}
LN_IN uint32_t ln_or(uint32_t a, uint32_t b) { return LIKELY(SMI2(a, b)) ? a | b : SV_EMPTY; }
LN_IN uint32_t ln_xor(uint32_t a, uint32_t b) { return LIKELY(SMI2(a, b)) ? (a ^ b) | STAG_SMI : SV_EMPTY; }
LN_IN uint32_t ln_shl(uint32_t a, uint32_t b) {
    if (!LIKELY(SMI2(a, b))) return SV_EMPTY;
    int32_t r = (int32_t)((uint32_t)((int32_t)a >> 3) << ((b >> 3) & 31u));
    return LIKELY((uint32_t)r + (1u << 28) < (1u << 29)) ? SMI(r) : SV_EMPTY;
}
LN_IN uint32_t ln_shr(uint32_t a, uint32_t b) { return LIKELY(SMI2(a, b)) ? SMI(((int32_t)a >> 3) >> ((b >> 3) & 31u)) : SV_EMPTY; }
LN_IN uint32_t ln_ushr(uint32_t a, uint32_t b) {
    if (!LIKELY(SMI2(a, b))) return SV_EMPTY;
    uint32_t r = (uint32_t)((int32_t)a >> 3) >> ((b >> 3) & 31u);
    return LIKELY(r < (1u << 28)) ? SMI(r) : SV_EMPTY;
}

/* Conditions. 2 means an exception where one is possible. */
LN_LEAF uint32_t ln_truthy_slow(uint32_t v) { LN_VM; return inline_truthy(vm, cage, UNP(v)); }
/* The constants tell whether `v` can be a number, a string or a rare primitive. */
LN_IN uint32_t ln_truthy(VmState *vm, uint32_t v, uint32_t number, uint32_t string, uint32_t other) {
    const uint8_t *cage = LN_CAGE;
    uint32_t rest = (number ? 1u << STAG_BOXED_DOUBLE : 0) | (string ? 1u << STAG_STRING : 0) | (other ? 1u << STAG_BIGINT | 1u << STAG_SYM_OR_CAP : 0);
    /* Up to `false` there are only the numbers from 0 to 3 and what is false. */
    if (v <= SV_FALSE) return number && ((1u << SMI(1) | 1u << SMI(2) | 1u << SMI(3)) >> v & 1u);
    if (LIKELY(!(rest * 0x01010101u >> (v & 31u) & 1u))) return 1;
    if (string && LIKELY(TAG(v) == STAG_STRING)) return LH(v - STAG_STRING) >> 32 != 0;
    return number || other ? ln_truthy_slow(v) : 0;
}
/* Strings of one length. */
LN_LEAF uint32_t ln_same_text(uint32_t a, uint32_t b) {
    LN_VM;
    const uint8_t *p = cage + (a - STAG_STRING), *q = cage + (b - STAG_STRING);
    uint32_t n = (uint32_t)(LH(a - STAG_STRING) >> 32), i = 0;
    if (((LH(a - STAG_STRING) ^ CELL_STRING_INLINE) | (LH(b - STAG_STRING) ^ CELL_STRING_INLINE)) & (0xffu | FLAG_TWO_BYTE)) return inline_str_strict_eq(vm, cage, UNP(a), UNP(b));
    p += OFF_STR_INLINE_DATA; q += OFF_STR_INLINE_DATA;
    if (n == 0) return 1;
    if (n < 8u) {
        /* Cells are padded to eight bytes. */
        uint64_t x, y;
        memcpy(&x, p, 8); memcpy(&y, q, 8);
        return (x ^ y) << (64u - n * 8u) == 0;
    }
    for (;;) {
        uint64_t x, y;
        memcpy(&x, p + i, 8); memcpy(&y, q + i, 8);
        if (x != y) return 0;
        if (i + 8u >= n) return 1;
        i = i + 16u > n ? n - 8u : i + 8u;
    }
}
LN_LEAF uint32_t ln_seq_slow(uint32_t a, uint32_t b) {
    LN_VM;
    double p, q;
    if (LIKELY(ln_f64(cage, a, &p) && ln_f64(cage, b, &q))) return p == q;
    uint64_t x = UNP(a), y = UNP(b);
    if (x < FIRST_TAG_BITS || y < FIRST_TAG_BITS) return u64_to_f64(x) == u64_to_f64(y);
    if ((x & PTAG_MASK) == PTAG_STRING && (y & PTAG_MASK) == PTAG_STRING) return inline_str_strict_eq(vm, cage, x, y);
    if ((x & PTAG_MASK) == PTAG_BIGINT && (y & PTAG_MASK) == PTAG_BIGINT) return ibex_slow_strict_eq(vm, x, y);
    return 0;
}
LN_LEAF uint32_t ln_seq_deep(uint32_t a, uint32_t b) {
    LN_VM;
    if (LIKELY(TAG(a) == STAG_STRING && TAG(b) == STAG_STRING)) return LH(a - STAG_STRING) >> 32 == LH(b - STAG_STRING) >> 32 && ln_same_text(a, b);
    return ln_seq_slow(a, b);
}
/* Only strings, numbers and BigInts can be equal with other bits. The mask repeats, so the shift needs no tag. */
#define LN_DEEP(v) ((1u << STAG_STRING | 1u << STAG_BIGINT | 1u << STAG_BOXED_DOUBLE | 1u << STAG_SMI) * 0x01010101u >> ((v) & 31u))
LN_IN uint32_t ln_seq(VmState *vm, uint32_t a, uint32_t b) {
    const uint8_t *cage = LN_CAGE;
    if (a == b) return LIKELY(TAG(a) != STAG_BOXED_DOUBLE) ? 1 : ln_seq_slow(a, b);
    if (LIKELY(!(LN_DEEP(a) & LN_DEEP(b) & 1u))) return 0;
    if (LIKELY(TAG(a) == STAG_STRING) && LIKELY(TAG(b) == STAG_STRING)) return LH(a - STAG_STRING) >> 32 == LH(b - STAG_STRING) >> 32 && ln_same_text(a, b);
    return LIKELY(TAG(a) == STAG_SMI) && LIKELY(TAG(b) == STAG_SMI) ? 0 : ln_seq_slow(a, b);
}
LN_IN uint32_t ln_seq_int(VmState *vm, uint32_t a, uint32_t n) { return a == n || (UNLIKELY(TAG(a) == STAG_BOXED_DOUBLE) && ln_seq_slow(a, n)); }
/* Whether `a` has the text of a literal of `n` one-byte units. `head` holds the first eight at most, moved to the
 * high end, and `text` all of them. The literal itself is not needed. */
LN_COLD uint32_t ln_spelled(uint32_t a, const char *text, uint32_t n) {
    LN_VM;
    const uint8_t *s = cage + (a - STAG_STRING), *data;
    uint32_t meta = (uint32_t)LH(a - STAG_STRING), units, bytes;
    if (!str_raw_view(vm, cage, s, meta, &data, &units, &bytes)) return 0;
    if (!(meta & FLAG_TWO_BYTE)) return memcmp(data, text, n) == 0;
    for (uint32_t i = 0; i < n; i++) if (rd_u16(data + i * 2u) != (uint8_t)text[i]) return 0;
    return 1;
}
LN_IN uint32_t ln_literal(VmState *vm, uint32_t a, uint32_t n, uint64_t head, const char *text) {
    const uint8_t *cage = LN_CAGE;
    if (TAG(a) != STAG_STRING || (uint32_t)(LH(a - STAG_STRING) >> 32) != n) return 0;
    if (n == 0) return 1;
    if (UNLIKELY((LH(a - STAG_STRING) & (0xffu | FLAG_TWO_BYTE)) != CELL_STRING_INLINE)) return ln_spelled(a, text, n);
    if (LW(a - STAG_STRING + OFF_STR_INLINE_DATA) << (n < 8u ? 64u - n * 8u : 0) != head) return 0;
    return n <= 8u || memcmp(cage + (a - STAG_STRING) + OFF_STR_INLINE_DATA + 8u, text + 8, n - 8u) == 0;
}
LN_IN uint32_t ln_nullish(uint32_t v) { return v == SV_UNDEFINED || v == SV_NULL; }
/* The same for a value that is mostly an object, whose next use then needs no test of the tag. */
LN_IN uint32_t ln_no_object(uint32_t v) { return UNLIKELY(TAG(v) != 0) && ln_nullish(v); }
LN_COLD uint32_t ln_eq_slow(LRoot *top, uint32_t a, uint32_t b) {
    LN_VM;
    if (TAG(a) == TAG(b)) return ln_seq_deep(a, b);
    ENTER();
    uint32_t r = ibex_slow_abstract_eq(vm, UNP(a), UNP(b));
    return vm->status == DISPATCH_OK ? r : 2u;
}
/* 3 means "take the slow call". */
LN_IN uint32_t ln_eq(uint32_t a, uint32_t b) {
    if (ln_nullish(a) | ln_nullish(b)) return ln_nullish(a) & ln_nullish(b);
    if (a == b && TAG(a) != STAG_BOXED_DOUBLE) return 1;
    if (TAG(a) == TAG(b) && (TAG(a) == 0 || TAG(a) == STAG_SMI)) return 0;
    return 3;
}
/* The order of two numbers or of two one-byte strings, or 3. */
LN_LEAF uint32_t lq_cmp(uint32_t op, uint32_t a, uint32_t b) {
    LN_VM;
    double p, q;
    if (LIKELY(ln_f64(cage, a, &p) && ln_f64(cage, b, &q))) return op == 0 ? p < q : op == 1 ? p <= q : op == 2 ? p > q : p >= q;
    if (TAG(a) != STAG_STRING || TAG(b) != STAG_STRING || (((LH(a - STAG_STRING) ^ CELL_STRING_INLINE) | (LH(b - STAG_STRING) ^ CELL_STRING_INLINE)) & (0xffu | FLAG_TWO_BYTE)) != 0) return 3;
    int32_t m = (int32_t)(LH(a - STAG_STRING) >> 32), n = (int32_t)(LH(b - STAG_STRING) >> 32), i = 0;
    const uint8_t *s = cage + (a - STAG_STRING) + OFF_STR_INLINE_DATA, *t = cage + (b - STAG_STRING) + OFF_STR_INLINE_DATA;
    while (i < m && i < n && s[i] == t[i]) i++;
    int32_t c = i < m && i < n ? s[i] - t[i] : m - n;
    return op == 0 ? c < 0 : op == 1 ? c <= 0 : op == 2 ? c > 0 : c >= 0;
}
LN_COLD uint32_t ln_cmp_slow(LRoot *top, uint32_t op, uint32_t a, uint32_t b) {
    LN_VM;
    uint32_t quick = lq_cmp(op, a, b);
    if (quick != 3u) return quick;
    uint64_t x = UNP(a), y = UNP(b);
    ENTER();
    uint32_t r = (op == 0 ? ibex_slow_lt : op == 1 ? ibex_slow_le : op == 2 ? ibex_slow_gt : ibex_slow_ge)(vm, x, y);
    return vm->status == DISPATCH_OK ? r : 2u;
}
LN_IN uint32_t ln_cmp(uint32_t op, uint32_t a, uint32_t b) {
    int32_t p = (int32_t)a, q = (int32_t)b;
    if (LIKELY(SMI2(a, b))) return op == 0 ? p < q : op == 1 ? p <= q : op == 2 ? p > q : p >= q;
    return 3;
}
/* `++a < b` */
LN_COLD uint32_t ln_incjl(LRoot *top, uint32_t a, uint32_t b, uint32_t *out) {
    LN_VM;
    top[0].v = b; top[1].v = 0;
    uint32_t x = ln_incdec(top + 1, a, 1);
    if (x == SV_EMPTY) return 2;
    top[1].v = x;
    uint32_t y = ln_incdec(top + 2, top[0].v, 0);
    if (y == SV_EMPTY) return 2;
    uint32_t r = ln_cmp_slow(top + 2, 0, top[1].v, y);
    *out = top[1].v;
    return r;
}
LN_LEAF uint32_t ln_typeof_slow(uint32_t v, uint32_t t) { LN_VM; return inline_typeof_matches(vm, cage, UNP(v), t); }
LN_IN uint32_t ln_isfn(VmState *vm, const uint8_t *cage, uint32_t v) {
    uint8_t k = (uint8_t)LH(v);
    if (k == CELL_CLOSURE) return 1;
    if (k == CELL_OBJECT || k == CELL_ARRAY) return v == vm->function_proto;
    return ln_typeof_slow(v, 7u);
}
/* Like `inline_typeof_matches`. */
LN_IN uint32_t ln_typeof(VmState *vm, const uint8_t *cage, uint32_t v, uint32_t t) {
    uint32_t r, kind = t & 0x7fu;
    if ((kind == 1u || kind > 4u) && UNLIKELY(TAG(v) == STAG_SYM_OR_CAP)) return ln_typeof_slow(v, t);
    switch (kind) {
    case 0: r = v == SV_UNDEFINED; break;
    case 1: r = v == SV_NULL || (TAG(v) == 0 && !ln_isfn(vm, cage, v)); break;
    case 2: r = v == SV_TRUE || v == SV_FALSE; break;
    case 3: r = TAG(v) == STAG_SMI || TAG(v) == STAG_BOXED_DOUBLE; break;
    case 4: r = TAG(v) == STAG_STRING; break;
    case 6: r = TAG(v) == STAG_BIGINT; break;
    case 7: r = TAG(v) == 0 && ln_isfn(vm, cage, v); break;
    case 8: r = TAG(v) == 0; break;
    default: return ln_typeof_slow(v, t);
    }
    return r ^ (t >> 7);
}
/* The position of the name of the type in the order of `ln_typeof`, as a number. */
LN_LEAF uint32_t ln_type_slow(VmState *vm, uint32_t v) { return ln_typeof_slow(v, 5u) ? SMI(5) : ln_typeof_slow(v, 7u) ? SMI(7) : SMI(1); }
LN_IN uint32_t ln_type(VmState *vm, const uint8_t *cage, uint32_t v) {
    if (TAG(v) == STAG_STRING) return SMI(4);
    if (TAG(v) == 0) return ln_isfn(vm, cage, v) ? SMI(7) : SMI(1);
    if (TAG(v) == STAG_SMI || TAG(v) == STAG_BOXED_DOUBLE) return SMI(3);
    if (TAG(v) == STAG_IMMEDIATE) return v == SV_UNDEFINED ? SMI(0) : v == SV_NULL ? SMI(1) : SMI(2);
    return TAG(v) == STAG_BIGINT ? SMI(6) : ln_type_slow(vm, v);
}
LN_LEAF uint32_t ln_typeof_val(uint32_t v) { LN_VM; return vm->typeof_strs[ln_type(vm, cage, v) >> 3] | STAG_STRING; }
#define SVB(x) ((x) ? SV_TRUE : SV_FALSE)

LN_IN uint32_t ln_new_cell(VmState *vm, uint8_t *cage, uint32_t v) {
    uint32_t p = ln_bump(vm, 16u);
    if (UNLIKELY(p == 0)) return SV_EMPTY;
    LH(p) = CELL_UPVAL_CELL; LW(p + 8u) = v;
    return p | STAG_CELL;
}
LN_COLD uint32_t ln_new_cell_slow(LRoot *top, uint32_t v) { LN_VM; ENTER(); return ln_ret(vm, ibex_slow_new_cell(vm, UNP(v))); }
LN_LEAF_STORE uint32_t ln_new_closure(uint32_t fn, uint32_t n, uint32_t v) {
    LN_VM;
    uint32_t p = ln_bump(vm, (24u + n * 4u + 7u) & ~7u);
    if (UNLIKELY(p == 0)) return SV_EMPTY;
    LH(p) = (uint64_t)(CELL_CLOSURE | (n << 16)) | ((uint64_t)fn << 32);
    LW(p + 8u) = vm->function_proto;
    LW(p + 16u) = (uint64_t)vm->cur_module_id << 32;
    for (uint32_t i = 0; i < n; i++) { LC(p + 24u + i * 4u) = v; __asm__("" : : : "memory"); }
    return p;
}
LN_COLD uint32_t ln_new_closure_slow(LRoot *top, uint32_t fn, uint32_t n, uint32_t v) {
    LN_VM;
    ENTER();
    uint32_t r = ln_ret(vm, n == 1u ? ibex_slow_new_closure1(vm, fn, UNP(v)) : ibex_slow_new_closure(vm, fn, n));
    if (r != SV_EMPTY) ln_remember(vm, r);
    return r;
}
LN_LEAF_STORE uint32_t ln_new_object(uint32_t cap) {
    LN_VM;
    uint32_t p = ln_bump(vm, (16u + cap * 4u + 7u) & ~7u);
    if (UNLIKELY(p == 0)) return SV_EMPTY;
    LH(p) = (uint64_t)(CELL_OBJECT | (cap << 16)) | ((uint64_t)vm->empty_shape_id << 32);
    LW(p + 8u) = (uint64_t)vm->object_proto << 32;
    for (uint32_t i = 0; i < cap; i += 2u) { LW(p + 16u + i * 4u) = SV_EMPTY | (uint64_t)SV_EMPTY << 32; __asm__("" : : : "memory"); }
    return p;
}
LN_COLD uint32_t ln_new_object_slow(LRoot *top, uint32_t cap) { LN_VM; ENTER(); return ln_ret(vm, ibex_slow_new_object(vm, cap)); }
/* `cap` is the inline capacity of the template. */
LN_IN uint32_t ln_new_literal(VmState *vm, uint8_t *cage, uint32_t tid, uint32_t cap) {
    const ObjTmplEntry *t = &vm->obj_tmpls[tid];
    if (UNLIKELY(!t->ready)) return SV_EMPTY;
    uint32_t p = ln_bump(vm, (16u + cap * 4u + 7u) & ~7u);
    if (UNLIKELY(p == 0)) return SV_EMPTY;
    LH(p) = (uint64_t)(CELL_OBJECT | (cap << 16)) | ((uint64_t)t->shape_id << 32);
    LW(p + 8u) = (uint64_t)vm->object_proto << 32;
    memcpy(cage + p + 16u, t->slots, cap * 4u);
    return p;
}
LN_COLD uint32_t ln_new_literal_slow(LRoot *top, uint32_t tid) {
    LN_VM;
    ENTER();
    uint32_t r = ln_ret(vm, ibex_slow_new_object_buf(vm, tid));
    if (r != SV_EMPTY) ln_remember(vm, r);
    return r;
}
/* An empty array with room for `cap` values, a multiple of four. `ln_extend_far` gives up the boxes of numbers. */
LN_LEAF_STORE uint32_t lq_new_array(uint32_t cap) {
    LN_VM;
    uint32_t p = cap <= 128u ? ln_bump(vm, LN_ARRAY_SIZE(cap)) : 0;
    if (UNLIKELY(p == 0)) return SV_EMPTY;
    LH(p) = CELL_SV_ARRAY | ((uint64_t)cap << 32); LW(p + 8u) = 0;
    /* Without the barrier the compiler would make a call of this. */
    for (uint32_t i = 0; i < cap; i += 4u) {
        LW(p + OFF_SVA_SLOTS + i * 4u) = SV_EMPTY | (uint64_t)SV_EMPTY << 32;
        LW(p + OFF_SVA_SLOTS + 8u + i * 4u) = SV_EMPTY | (uint64_t)SV_EMPTY << 32;
        __asm__("" : : : "memory");
    }
    return ln_array_cell(vm, p + 16u + cap * 4u, p, 0, 1u);
}
LN_COLD uint32_t ln_new_array(LRoot *top, uint32_t cap) {
    LN_VM;
    uint32_t v = lq_new_array(cap);
    if (LIKELY(v != SV_EMPTY)) return v;
    ENTER();
    return ln_ret(vm, ibex_slow_new_array(vm, cap / 2u));
}
LN_NI uint32_t ln_new_array_buf(LRoot *top, uint32_t tid) {
    LN_VM;
    ENTER();
    uint64_t r;
    if (ibex_aot_try_new_array_buf(vm, cage, tid, &r)) return (uint32_t)r;
    return ln_ret(vm, ibex_slow_new_array_buf(vm, tid));
}
LN_COLD uint32_t ln_str(LRoot *top, uint32_t sid) { LN_VM; ENTER(); return ln_ret(vm, ibex_slow_load_str(vm, sid)); }
/* Numbers outside the SmallInt range live in the first root slots. */
LN_COLD uint32_t ln_const(LRoot *top, uint32_t slot, uint64_t bits) {
    LN_VM;
    ENTER();
    uint32_t v = ln_pack(vm, bits);
    if (v != SV_EMPTY) vm->lean_base[slot] = v;
    return v;
}
