/* @ref LLP 0004#enumerated-keys — a matching cached own key proves membership. */
static inline int ibex_aot_enum_key(const VmState *vm, const uint8_t *cage,
    uint64_t keys, uint64_t index, uint64_t obj, uint64_t *key) {
    if ((keys & PTAG_MASK) != PTAG_OBJECT || (obj & PTAG_MASK) != PTAG_OBJECT ||
        index >= FIRST_TAG_BITS) return 0;
    double d = u64_to_f64(index);
    if (!(d >= 0.0 && d < 16.0)) return 0;
    uint32_t i = (uint32_t)d;
    const uint8_t *array = cage + (uint32_t)keys;
    if ((double)i != d || array[0] != CELL_ARRAY || !(rd_u32(array) >> 16) ||
        i >= rd_u32(array + 4)) return 0;
    uint32_t storage = rd_u32(array + 12);
    if (!storage || i >= rd_u32(cage + storage + OFF_SVA_LEN)) return 0;
    uint32_t sv = rd_u32(cage + storage + OFF_SVA_SLOTS + 4u * i);
    const uint8_t *o = cage + (uint32_t)obj;
    uint32_t shape = rd_u32(o + 4);
    if ((sv & STAG_MASK) != STAG_STRING || o[0] != CELL_OBJECT || !shape) return 0;
    const ForInCacheEntry *entry = &vm->for_in_cache[shape & 255u];
    if (entry->shape_id != shape || i >= entry->count || entry->keys[i] != sv) return 0;
    *key = PTAG_STRING | (uint64_t)(sv & ~STAG_MASK);
    return 1;
}
