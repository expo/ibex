/* @ref LLP 0037.000.000#3 — the backing and the object offsets are valid
 * until the next operation that can collect. No such operation is admitted
 * inside a turn. A failed write must not touch the remembered set. */
typedef struct {
    uint8_t *slots;
    uint32_t len;
    int direct;
} TurnArray;
INLINE int turn_array(VmState *vm, uint64_t v, TurnArray *out) {
    if (!obj(v))
        return 0;
    uint8_t *c = vm->cage_base, *a = c + (uint32_t)v;
    uint32_t m = word(a);
    if ((m & (255u | FLAG_ARRAY_HAS_INDEX_PROPS | FLAG_FROZEN)) != CELL_ARRAY || (m >> 16) != 1)
        return 0;
    uint32_t len = word(a + OFF_HDR_EXTRA), st = word(a + OFF_ARR_STORAGE);
    if (!st || len >= 0x10000000u || len > word(c + st + OFF_SVA_LEN) ||
        len > word(c + st + OFF_HDR_EXTRA))
        return 0;
    *out = (TurnArray){c + st + OFF_SVA_SLOTS, len,
                       st - vm->nursery_start < vm->nursery_size || (word(c + st) & FLAG_REMEMBERED)};
    return 1;
}
INLINE int turn_array_load(const TurnArray *a, uint32_t key, uint32_t *out) {
    if (key >= a->len)
        return 0;
    uint32_t v = word(a->slots + 4u * key);
    if (!v || v == SV_EMPTY || (v & STAG_MASK) != STAG_OBJECT)
        return 0;
    *out = v;
    return 1;
}
INLINE int turn_array_write(const VmState *vm, const TurnArray *a, uint32_t key, uint32_t v) {
    if (key >= a->len || word(a->slots + 4u * key) == SV_EMPTY)
        return 0;
    return a->direct || v - vm->nursery_start >= vm->nursery_size;
}
INLINE int turn_field(const VmState *vm, uint64_t receiver, uint32_t off, const Pic4 *pic, double *out) {
    uint8_t *c = vm->cage_base;
    /* Receiver writes live in the private transaction until commit. */
    if ((PTAG_OBJECT | off) == receiver || c[off] != CELL_OBJECT || !word(c + off + 4))
        return 0;
    uint8_t *p = slot(c + off, pic);
    if (!p)
        return 0;
    uint64_t value = unpack_sv(c, word(p));
    if (value >= FIRST_TAG_BITS)
        return 0;
    *out = u64_to_f64(value);
    return 1;
}

/* @ref LLP 0037.000#280 — records cannot be written in this region.
 * The only destinations are typed buffers, array elements and the
 * receiver, which turn_field excludes. No collection or guest effects
 * can intervene. Keep exactly one checked number per generated read. */
typedef struct {
    uint32_t object;
    double value;
} TurnRead;
INLINE int turn_read(const VmState *vm, uint64_t receiver, uint32_t off, const Pic4 *pic, double *out,
                     TurnRead *r, int check) {
    if (off && off == r->object) {
        if (check) {
            double expected;
            if (!turn_field(vm, receiver, off, pic, &expected) || memcmp(&expected, &r->value, sizeof(expected)))
                __builtin_trap();
        }
        COUNT(reused);
        *out = r->value;
        return 1;
    }
    if (!turn_field(vm, receiver, off, pic, out))
        return 0;
    *r = (TurnRead){off, *out};
    return 1;
}
