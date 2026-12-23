#ifndef IBEX_EXPORT_READ_H
#define IBEX_EXPORT_READ_H
/* An import reads a namespace property whose getter returns one captured cell.
 * @ref LLP 0001#8 — charge the getter's entry tick, and keep its stack check. */
/* Read a captured cell, as an import of another module's binding does. */
IBEX_ALWAYS_INLINE int captured_cell(
    const uint8_t *cage, uint64_t closure, uint32_t index, uint64_t *value
) {
    uint32_t capture, kind, sv;
    memcpy(&capture, cage + (uint32_t)closure + OFF_CL_UPVALS + (size_t)index * 4u, 4);
    if ((capture & STAG_MASK) != STAG_CELL) return 0;
    const uint8_t *cell = cage + (capture & ~7u);
    memcpy(&kind, cell, 4);
    if ((kind & 0xffu) != CELL_UPVAL_CELL) return 0;
    memcpy(&sv, cell + OFF_UPVAL_VALUE, 4);
    if (sv == SV_EMPTY) return 0;
    *value = unpack_sv(cage, sv);
    return 1;
}
/* Match the two bodies that `compile_module_export_getter` gives a local binding.
 * Returns the value's capture index, with EXPORT_READY set when the next capture
 * must hold `true` first, or -1. An uninitialized one runs the real getter, which throws. */
#define EXPORT_READY 0x100
IBEX_ALWAYS_INLINE int export_getter_body(const uint8_t *code) {
    if (code[0] == OP_GET_UPVAL)
        return code[3] == OP_LOAD_CELL && code[5] == code[1] && code[6] == OP_RET && code[7] == code[4]
            ? code[2] : -1;
    if (code[0] != OP_GET_UPVALS || code[3] != 2u || code[4] != OP_LOAD_CELL || code[6] != code[1] + 1
        || code[7] != OP_JTRUE8 || code[8] != code[5] || (int8_t)code[9] <= 0) return -1;
    const uint8_t *read = code + 7 + code[9];
    return read[0] == OP_LOAD_CELL && read[2] == code[1] && read[3] == OP_RET && read[4] == read[1]
        ? code[2] | EXPORT_READY : -1;
}
/* The room a getter's frame would need. */
IBEX_ALWAYS_INLINE int getter_fits(
    const VmState *vm, const CallFrame *fp, const uint64_t *regs, uintptr_t num_regs
) {
    return fp + 1 < vm->frames_end && (size_t)(vm->reg_stack_end - (regs + fp->num_regs)) >= num_regs;
}
IBEX_ALWAYS_INLINE int read_export(const uint8_t *cage, uint64_t closure, int captures, uint64_t *value) {
    uint32_t index = (uint32_t)captures & 0xffu;
    uint64_t ready;
    if ((captures & EXPORT_READY) && !(captured_cell(cage, closure, index + 1u, &ready) && ready == ETAG_TRUE))
        return 0;
    return captured_cell(cage, closure, index, value);
}
/* Find the closure behind a cached own accessor `e`, whose shape the caller has
 * checked. Returns its cage offset, or 0 for anything but this module's closure. */
IBEX_ALWAYS_INLINE uint32_t cached_getter(
    const VmState *vm, const uint8_t *cage, const uint8_t *obj, uint32_t meta, const PicEntry *e,
    uint32_t *fn_id
) {
    if ((e->kind_epoch & 0xffu) != PIC_OWN_GETTER) return 0;
    uint32_t acc, getter, module;
    if (e->slot < meta >> 16) {
        memcpy(&acc, obj + OFF_OBJ_SLOTS + (size_t)e->slot * 4u, 4);
    } else {
        uint32_t off, len, index = e->slot - (meta >> 16);
        memcpy(&off, obj + OFF_OBJ_OVERFLOW, 4);
        if (off == 0u) return 0;
        memcpy(&len, cage + off + OFF_SVA_LEN, 4);
        if (index >= len) return 0;
        memcpy(&acc, cage + off + OFF_SVA_SLOTS + (size_t)index * 4u, 4);
    }
    if ((acc & STAG_MASK) != STAG_CELL) return 0;
    memcpy(&getter, cage + (acc & ~7u) + OFF_SVA_SLOTS, 4);
    if ((getter & STAG_MASK) != STAG_OBJECT) return 0;
    getter &= ~7u;
    uint64_t header;
    memcpy(&header, cage + getter, 8);
    memcpy(&module, cage + getter + OFF_CL_MOD_ID, 4);
    if ((uint8_t)header != CELL_CLOSURE || module != vm->cur_module_id) return 0;
    *fn_id = (uint32_t)(header >> 32);
    return getter;
}
IBEX_ALWAYS_INLINE int export_captures(const VmState *vm, uint32_t fn_id) {
    if (fn_id >= vm->num_funcs) return -1;
    const FuncExecMeta *fm = &vm->funcs[fn_id];
    return fm->code && !fm->aot_fn ? export_getter_body(fm->code) : -1;
}
/* Read an export at a site's first visits, or return the closure of another getter. The
 * words then hold what `known_export_read` needs. Out of line: the dispatch loop has no
 * registers to spare. */
static __attribute__((noinline)) int try_export_read(
    const VmState *vm, const uint8_t *cage, const CallFrame *fp, const uint64_t *regs,
    const uint8_t *obj, uint32_t meta, const PicEntry *e, uintptr_t words[4], uint64_t *value
) {
    uint32_t id = 0, getter = vm->gc_stress ? 0u : cached_getter(vm, cage, obj, meta, e, &id);
    if (!getter) return 0;
    int captures = export_captures(vm, id);
    if (captures >= 0 && getter_fits(vm, fp, regs, vm->funcs[id].num_regs)
        && read_export(cage, getter, captures, value)) {
        words[1] = vm->funcs[id].num_regs;
        words[3] = ((uintptr_t)captures << 32) | id;
        return 1;
    }
    *value = PTAG_OBJECT | getter;
    return 2;
}
/* Read an export whose getter body this site has matched. It is fixed for its function id. */
static __attribute__((noinline)) int known_export_read(
    const VmState *vm, const uint8_t *cage, const CallFrame *fp, uint64_t *regs,
    const uint8_t *ip, const PicEntry *entries, const uintptr_t *words
) {
    const PicEntry *e = entries + (words[4] & 3u);
    uint64_t receiver = regs[ip[2]], header;
    if ((receiver & PTAG_MASK) != PTAG_OBJECT || !getter_fits(vm, fp, regs, words[1])) return 0;
    const uint8_t *obj = cage + (uint32_t)receiver;
    memcpy(&header, obj, 8);
    if ((uint8_t)header != CELL_OBJECT || header >> 32 != e->shape_id) return 0;
    uint32_t id, getter = cached_getter(vm, cage, obj, (uint32_t)header, e, &id);
    return getter && id == (uint32_t)words[3]
        && read_export(cage, getter, (int)(words[3] >> 32), &regs[ip[1]]);
}
#endif
