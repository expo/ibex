#ifndef IBEX_VF_DENSE
#define IBEX_VF_DENSE
IBEX_ALWAYS_INLINE int vf_dense(const VmState *vm, uint64_t v, uint32_t *length, const uint8_t **data) {
    if ((v & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *c = vm->cage_base, *o = c + (uint32_t)v;
    uint32_t m = rd_u32(o);
    if ((m & (255u | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY || (m >> 16) != 1u ||
        rd_u32(o + OFF_ARR_PROPS) || rd_u32(o + OFF_ARR_PROTO) != vm->array_proto) return 0;
    uint32_t s = rd_u32(o + OFF_ARR_STORAGE);
    *length = rd_u32(o + OFF_HDR_EXTRA);
    *data = c + s + OFF_SVA_SLOTS;
    return s && *length <= rd_u32(c + s + OFF_SVA_LEN) && *length <= rd_u32(c + s + OFF_HDR_EXTRA);
}
#endif
