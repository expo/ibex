/* @ref LLP 0037.000.000#3 — check the live representation where the
 * caller still has both operands. Defer the complete write (including
 * its barrier) for an older receiver. No store can precede a miss. */
#ifdef IBEX_COMMON_WRITE
IBEX_ALWAYS_INLINE int ib4_write_young(VmState *vm, uint8_t *cage, uint32_t off, uint32_t slot, uint64_t value) {
    _Static_assert(STAG_OBJECT == 0 && PTAG_CELL == PTAG_OBJECT + (UINT64_C(1)<<48), "pointer tags");
#ifdef IBEX_INTEGER_STORE
    /* @ref LLP 0037.000#184 — only an exact small integer can pass
     * both tests. No pointer is created or installed in the heap. */
    uint32_t number;
    if (IBEX_INTEGER_STORE(slot) && value < FIRST_TAG_BITS && pack_sv_noalloc(value,&number)) {
        memcpy(cage + off + slot, &number, 4);
        return 1;
    }
#endif
    if (value >= PTAG_OBJECT && (value & 7u) == 0 &&
            off - vm->nursery_start < vm->nursery_size) {
        uint32_t sv=(uint32_t)value | ((value & PTAG_MASK) == PTAG_OBJECT ? STAG_OBJECT : STAG_CELL);
        memcpy(cage + off + slot, &sv, 4);
        return 1;
    }
    return ibex_aot_store_slot(vm,cage,off,slot,value);
}
#define ibex_aot_store_slot ib4_write_young
#endif

#ifdef IBEX_COMMON_COMPARE
IBEX_ALWAYS_INLINE uint32_t ib4_equal_size(VmState *vm, const uint8_t *cage, uint64_t a, uint64_t b) {
    if (a == b) return 1;
    if (rd_u32(cage+(uint32_t)a+OFF_HDR_EXTRA) != rd_u32(cage+(uint32_t)b+OFF_HDR_EXTRA)) return 0;
    return ibex_aot_str_eq(vm,cage,a,b);
}
#undef inline_str_strict_eq
#define inline_str_strict_eq ib4_equal_size
#endif
