/* @ref LLP 0037.000#110 — the method and each argument are already live.
 * No allocation, write barrier slow path or JS observation inside the span. */
IBEX_ALWAYS_INLINE int ibex_aot_push_strings(VmState *vm, uint8_t *cage,
    uint64_t callee, uint64_t receiver, const uint64_t *args, uint32_t count, uint64_t *out) {
    if ((callee & PTAG_MASK) != PTAG_OBJECT || (receiver & PTAG_MASK) != PTAG_OBJECT ||
        vm->gc_stress || vm->array_push_clean_epoch != vm->proto_epoch ||
        vm->aot_depth >= IBEX_AOT_MAX_DEPTH || count > 8u) return 0;
    const uint8_t *fn = cage + (uint32_t)callee;
    if ((rd_u32(fn) & (255u | FLAG_NF_BOUND_PTR)) != CELL_NATIVE_FN ||
        rd_u32(fn + OFF_HDR_EXTRA) != BID_ARRAY_PUSH || rd_u32(fn + OFF_NF_BOUND_CAP)) return 0;

    /* Only packed arrays with ordinary writable length, no own descriptors
     * and an index-clean prototype chain. Growth takes the original call. */
    uint8_t *a = cage + (uint32_t)receiver;
    uint32_t meta = rd_u32(a);
    if ((meta & (0xffff00ffu | FLAG_ARRAY_HAS_INDEX_PROPS | FLAG_FROZEN)) != (CELL_ARRAY | (1u << 16)) ||
        rd_u32(a + OFF_ARR_PROTO) != vm->array_proto || rd_u32(a + OFF_ARR_PROPS)) return 0;
    uint32_t len = rd_u32(a + OFF_HDR_EXTRA), storage = rd_u32(a + OFF_ARR_STORAGE);
    if (!storage || len > INT32_MAX - count) return 0;
    uint8_t *st = cage + storage;
    if (*st != CELL_SV_ARRAY || rd_u32(st + OFF_SVA_LEN) != len || rd_u32(st + OFF_HDR_EXTRA) < len + count ||
        ((storage - vm->nursery_start) >= vm->nursery_size && !(rd_u32(st) & FLAG_REMEMBERED))) return 0;
    uint32_t sv[8];
    for (uint32_t i = 0; i < count; ++i) {
        if ((args[i] & PTAG_MASK) != PTAG_STRING) return 0;
        sv[i] = (uint32_t)args[i] | STAG_STRING;
    }
    memcpy(st + OFF_SVA_SLOTS + (size_t)len * 4u, sv, 4u * count);
    len += count;
    memcpy(st + OFF_SVA_LEN, &len, 4);
    memcpy(a + OFF_HDR_EXTRA, &len, 4);
    *out = f64_to_u64((double)len);
    return 1;
}
