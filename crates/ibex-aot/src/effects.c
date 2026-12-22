#ifndef IBEX_CALLBACK_TRAVERSAL
#define IBEX_CALLBACK_TRAVERSAL
/* @ref LLP 0037.000#64 — snapshot dense cells in expression order without invoking accessors. */
static inline int ibex_collect_callbacks(VmState *vm, const CallFrame *fp, const IbexAotRegFn *table,
    const uint8_t *slots, uint32_t n, uint64_t *values, IbexAotRegFn *entries) {
    const uint8_t *cage = vm->cage_base;
    const uint8_t *captures = cage + (uint32_t)fp->closure + OFF_CL_UPVALS;
    for (uint32_t i = 0; i < n; ++i) {
        uint32_t box = rd_u32(captures + 4u*slots[i]);
        if (!box || (box & STAG_MASK) != STAG_OBJECT) return 0;
        const uint8_t *o = cage + box;
        uint32_t meta = rd_u32(o);
        if ((meta & (0xffu | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY ||
            (meta >> 16) != 1 || !rd_u32(o + OFF_HDR_EXTRA)) return 0;
        uint32_t st = rd_u32(o + OFF_ARR_STORAGE);
        if (!st || !rd_u32(cage + st + OFF_SVA_LEN) || !rd_u32(cage + st + OFF_HDR_EXTRA)) return 0;
        uint32_t sv = rd_u32(cage + st + OFF_SVA_SLOTS);
        if (!sv || (sv & STAG_MASK) != STAG_OBJECT) return 0;
        values[i] = PTAG_OBJECT | sv;
        entries[i] = aot_reg_entry(vm, cage, table, values[i]);
        if (!entries[i]) return 0;
    }
    return 1;
}
#endif
