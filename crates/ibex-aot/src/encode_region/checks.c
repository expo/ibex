#ifndef IBEX_AOT_ENCODE_CHECKS
#define IBEX_AOT_ENCODE_CHECKS
static inline int ibex_encode_builtin(const uint8_t *c, uint64_t v, unsigned id) {
    if ((v & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *f = c + (uint32_t)v;
    return *f == CELL_NATIVE_FN && !(rd_u32(f) & FLAG_NF_BOUND_PTR) &&
        !rd_u32(f + OFF_NF_BOUND_CAP) && rd_u32(f + OFF_HDR_EXTRA) == id;
}
static inline int ibex_encode_closure(VmState *vm, uint64_t v, uint32_t id, IbexAotFn expected) {
    if ((v & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *f = vm->cage_base + (uint32_t)v;
    return *f == CELL_CLOSURE && rd_u32(f + OFF_CL_MOD_ID) == vm->cur_module_id &&
        rd_u32(f + OFF_HDR_EXTRA) == id && vm->funcs[id].code &&
        vm->funcs[id].aot_fn == expected && !(vm->funcs[id].flags & FUNC_FLAG_CLASS_CTOR);
}
static inline uint8_t *ibex_encode_slot(uint8_t *obj, uint32_t shape, uint32_t cap, const Pic4 *ic) {
    const PicEntry *pe = ic->entries;
    return pe->shape_id == shape && (uint8_t)pe->kind_epoch == PIC_OWN_INLINE && pe->slot < cap
        ? obj + OFF_OBJ_SLOTS + 4u * pe->slot : NULL;
}
#endif
