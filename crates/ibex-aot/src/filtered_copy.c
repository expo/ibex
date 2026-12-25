#ifndef IBEX_AOT_FILTERED_COPY
#define IBEX_AOT_FILTERED_COPY
/* @ref LLP 0004#filtered-property-copies — shape and slot checks precede all writes. */
extern uint64_t ibex_aot_copy_layout(VmState *, uint64_t, uint32_t, uint32_t, const uint32_t *, uint32_t);

/* The method that the loop calls, or a value that is not an object. */
static inline uint64_t ibex_aot_copy_cell(const uint8_t *cage, uint64_t cell) {
    return (cell & PTAG_MASK) == PTAG_CELL ? unpack_sv(cage, rd_u32(cage + (uint32_t)cell + OFF_UPVAL_VALUE)) : ETAG_UNDEFINED;
}
static inline uint64_t ibex_aot_copy_element(const uint8_t *cage, uint64_t list, uint32_t i) {
    const uint8_t *a = cage + (uint32_t)list;
    if ((list & PTAG_MASK) != PTAG_OBJECT || *a != CELL_ARRAY || rd_u32(a) >> 16 == 0 || i >= rd_u32(a + 4)) return ETAG_UNDEFINED;
    const uint8_t *st = cage + rd_u32(a + OFF_ARR_STORAGE);
    return st != cage && i < rd_u32(st + OFF_SVA_LEN) ? unpack_sv(cage, rd_u32(st + OFF_SVA_SLOTS + i * 4u)) : ETAG_UNDEFINED;
}
static int ibex_aot_filtered_copy(VmState *vm, uint8_t *cage, uint64_t site,
    uint64_t from, uint64_t to, uint64_t fn, uint16_t atom, const Pic4 *pic,
    const uint32_t *excluded, uint32_t count, uint32_t *budget) {
    if (vm->gc_stress || (from & PTAG_MASK) != PTAG_OBJECT || (to & PTAG_MASK) != PTAG_OBJECT ||
        from == to || !vm->object_proto) return 0;
    const uint8_t *src = cage + (uint32_t)from;
    uint8_t *dst = cage + (uint32_t)to;
    uint32_t shape = rd_u32(src + 4), proto = rd_u32(src + OFF_OBJ_PROTO);
    if (*src != CELL_OBJECT || !shape ||
        (proto && (proto != vm->object_proto || vm->for_in_clean_epoch != vm->proto_epoch)) ||
        rd_u32(dst) != (CELL_OBJECT | (4u << 16)) || rd_u32(dst + 4) != vm->empty_shape_id ||
        rd_u32(dst + OFF_OBJ_PROTO) != vm->object_proto || rd_u32(dst + OFF_OBJ_OVERFLOW) ||
        (uint32_t)to < vm->nursery_start || (uint32_t)to >= vm->nursery_ptr) return 0;
    const ForInCacheEntry *keys = &vm->for_in_cache[shape & 255u];
    if (keys->shape_id != shape || !keys->count || keys->count > 16u || *budget <= keys->count) return 0;
    uint64_t call;
    if ((fn & PTAG_MASK) != PTAG_OBJECT || cage[(uint32_t)fn] != CELL_NATIVE_FN ||
        rd_u32(cage + (uint32_t)fn + 4) != BID_OBJECT_PROTO_HAS_OWN ||
        rd_u32(cage + (uint32_t)fn + OFF_NF_BOUND_CAP) ||
        (!aot_proto_method(vm, cage, fn, SYNTH_SHAPE_FUNCTION, pic, &call) &&
         !ibex_aot_get_callee(vm, cage, fn, atom, pic, &call)) ||
        (call & PTAG_MASK) != PTAG_OBJECT || cage[(uint32_t)call] != CELL_NATIVE_FN ||
        rd_u32(cage + (uint32_t)call + 4) != BID_FUNCTION_CALL ||
        rd_u32(cage + (uint32_t)call + OFF_NF_BOUND_CAP)) return 0;
    for (uint32_t j = 0; j < count; ++j) if (!vm->mod_strings[excluded[j]]) return 0;
    const uint8_t *parent = cage + vm->object_proto;
    if (*parent != CELL_OBJECT || rd_u32(parent + OFF_OBJ_PROTO)) return 0;
    uint64_t plan = ibex_aot_copy_layout(vm, site, shape, rd_u32(parent + 4), excluded, count);
    uint32_t result = (uint32_t)(plan >> 32), n = plan & 255u, slots = (uint32_t)plan >> 8;
    if (!result || n > 4u) return 0;
    uint32_t values[4];
    for (uint32_t j = 0; j < n; ++j, slots >>= 4) {
        uint32_t slot = slots & 15u;
        if (slot >= (rd_u32(src) >> 16)) return 0;
        uint32_t v = rd_u32(src + OFF_OBJ_SLOTS + 4u * slot);
        if (v == SV_EMPTY || (v & STAG_MASK) == STAG_BOXED_DOUBLE) return 0;
        values[j] = v;
    }
    /* Nursery receiver. No calls, collection or exits during publication. */
    memcpy(dst + OFF_OBJ_SLOTS, values, n * sizeof(uint32_t));
    memcpy(dst + 4, &result, sizeof(result));
    *budget -= keys->count - 1u;
    return 1;
}
#endif
