/* @ref LLP 0024#123-property-access — a method load with a leaf getter
 * does not need to spill the caller before resolving the live binding. */
static inline int aot_method_getter(VmState *vm, CallFrame *fp, uint8_t *cage,
                                   uint64_t receiver, const Pic4 *pic, uint32_t budget, uint64_t *value) {
    const PicEntry *e = pic->entries;
    if ((e->kind_epoch & 255u) != PIC_OWN_GETTER || (receiver & PTAG_MASK) != PTAG_OBJECT ||
        budget <= 1u || vm->gc_stress || vm->aot_depth >= IBEX_AOT_MAX_DEPTH ||
        fp + 1 >= vm->frames_end) return 0;
    const uint8_t *p = cage + (uint32_t)receiver;
    uint64_t acc;
    if (*p != CELL_OBJECT || rd_u32(p + 4) != e->shape_id ||
        !inline_read_own_slot(cage, p, rd_u32(p) >> 16, e->slot, &acc) ||
        (acc & PTAG_MASK) != PTAG_CELL || !(uint32_t)acc) return 0;
    uint32_t sv = rd_u32(cage + (uint32_t)acc + OFF_SVA_SLOTS);
    if (!sv || (sv & STAG_MASK) != STAG_OBJECT) return 0;
    const uint8_t *cl = cage + sv;
    if (*cl != CELL_CLOSURE || rd_u32(cl + OFF_CL_MOD_ID) != vm->cur_module_id) return 0;
    uint32_t id = rd_u32(cl + 4);
    if (id >= vm->num_funcs) return 0;
    const FuncExecMeta *gm = &vm->funcs[id];
    if (!gm->aot_fn || !gm->code || (gm->flags & IBEX_GETTER_EXCLUDED) ||
        vm->reg_stack_end - (fp->regs + fp->num_regs) < gm->num_regs) return 0;
    return try_leaf_getter(cage, PTAG_OBJECT | sv, receiver, gm->code, value);
}
