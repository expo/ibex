#ifndef IBEX_LINKED_GUARDS
#define IBEX_LINKED_GUARDS
/* @ref LLP 0037.000#113 — share the live identity checks across native backends. */
IBEX_ALWAYS_INLINE uint32_t word(const uint8_t *p) {
    uint32_t a;
    memcpy(&a, p, 4);
    return a;
}
IBEX_ALWAYS_INLINE int obj(uint64_t v) { return (v & PTAG_MASK) == PTAG_OBJECT && (uint32_t)v; }
IBEX_ALWAYS_INLINE int clo(const VmState *vm, uint64_t v, uint32_t id) {
    const uint8_t *c = vm->cage_base;
    if (!obj(v))
        return 0;
    const uint8_t *o = c + (uint32_t)v;
    return *o == CELL_CLOSURE && word(o + 4) == id && word(o + OFF_CL_MOD_ID) == vm->cur_module_id &&
           (word(o) >> 16) == vm->funcs[id].num_upvalues;
}
IBEX_ALWAYS_INLINE int native(const VmState *vm, uint64_t v, uint32_t id) {
    if (!obj(v))
        return 0;
    const uint8_t *o = vm->cage_base + (uint32_t)v;
    return *o == CELL_NATIVE_FN && word(o + 4) == id && !(word(o) & FLAG_NF_BOUND_PTR) &&
           !word(o + OFF_NF_BOUND_CAP);
}
#endif
