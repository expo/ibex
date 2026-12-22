/* @ref LLP 0037.000#101 — non-collecting string operations in a captured loop. */
#ifndef IBEX_AOT_STRING_REGIONS
#define IBEX_AOT_STRING_REGIONS

/* A current data slot on a primitive string. Check the actual function
 * after lookup even if the holder's shape has not changed. */
IBEX_ALWAYS_INLINE int sr_method(
    VmState *vm, const Pic4 *ic, uint64_t text, uint32_t builtin, uint64_t *value
) {
    if ((text & PTAG_MASK) != PTAG_STRING) return 0;
    const uint8_t *cage = vm->cage_base, *s = cage + (uint32_t)text;
    uint64_t header;
    memcpy(&header, s, 8);
    if (!inline_pic_get_synth_cell(vm, cage, s, header, SYNTH_SHAPE_STRING, ic, value) ||
        (*value & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *fn = cage + (uint32_t)*value;
    return (rd_u32(fn) & (0xffu | FLAG_NF_BOUND_PTR)) == CELL_NATIVE_FN &&
        rd_u32(fn + OFF_HDR_EXTRA) == builtin && !rd_u32(fn + OFF_NF_BOUND_CAP);
}

IBEX_ALWAYS_INLINE int sr_char(
    VmState *vm, const Pic4 *ic, uint64_t text, uint64_t index_cell, uint64_t result_cell, uint64_t *result
) {
    uint8_t *cage = vm->cage_base;
    uint32_t index = rd_u32(cage + (uint32_t)index_cell + OFF_UPVAL_VALUE);
    uint64_t method;
    if ((index & STAG_MASK) != STAG_SMI ||
        !sr_method(vm, ic, text, BID_STRING_CHAR_CODE_AT, &method)) return 0;
    const uint8_t *s = cage + (uint32_t)text, *data;
    uint32_t meta = rd_u32(s), units, bytes, i = (uint32_t)((int32_t)index >> 3);
    if (!str_raw_view(vm, cage, s, meta, &data, &units, &bytes) || i >= units) return 0;
    uint16_t ch;
    if (meta & FLAG_TWO_BYTE) memcpy(&ch, data + (size_t)i * 2u, 2);
    else ch = data[i];
    /* Both cells are verifier-proven. A code unit is always a small
     * integer, so this store needs no barrier or allocation. */
    uint32_t packed = ((uint32_t)ch << 3) | STAG_SMI;
    memcpy(cage + (uint32_t)result_cell + OFF_UPVAL_VALUE, &packed, 4);
    *result = f64_to_u64((double)ch);
    return 1;
}

/* Same representation as a string-first literal after its first push. */
IBEX_ALWAYS_INLINE uint64_t sr_array(VmState *vm, uint32_t off, uint32_t count, const uint32_t *items) {
    uint64_t storage[2] = { CELL_SV_ARRAY | (UINT64_C(4) << 32), count };
    uint64_t header[3] = {
        CELL_ARRAY | (1u << 16) | ((uint64_t)count << 32),
        vm->array_proto | ((uint64_t)off << 32),
        (uint64_t)vm->empty_shape_id << 32
    };
    uint8_t *p = vm->cage_base + off;
    memcpy(p, storage, 16);
    memcpy(p + 16, items, 16);
    memcpy(p + 32, header, SIZE_ARRAY_CELL);
    return PTAG_OBJECT | (uint64_t)(off + 32u);
}
#endif
