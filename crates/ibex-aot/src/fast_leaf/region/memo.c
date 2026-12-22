/* @ref LLP 0037.000#72 — guarded read-through of a cached byte.
 * Constructor feedback may move old overflow fields inline. Resolve their
 * logical indices against the actual capacity, including the store sites. */
IBEX_ALWAYS_INLINE int memo_inline_slot(const Pic4 *ic, uint32_t shape, uint32_t cap, uint32_t *out) {
    const PicEntry *e = ic->entries;
    if (e->shape_id != shape || (uint8_t)e->kind_epoch != PIC_OWN_OVERFLOW ||
        e->aux_u32 >= cap || e->slot >= cap - e->aux_u32) return 0;
    *out = e->slot + e->aux_u32;
    return 1;
}

/* The caller has checked the compiled entry. Only a fully verified
 * LEAF_MEMO_READ and LEAF_READ_ADVANCE may commit. No raw address
 * survives the call. Any miss retries through the original method path. */
IBEX_ALWAYS_INLINE int ibex_memo_read_byte(VmState *vm, CallFrame *fp, uint64_t closure,
    uint64_t receiver, uint32_t id, uint32_t budget, uint64_t *out) {
    if (vm->gc_stress || budget <= 2 || vm->aot_depth + 2 > IBEX_AOT_MAX_DEPTH ||
        vm->frames_end - fp <= 2 || (closure & PTAG_MASK) != PTAG_OBJECT ||
        (receiver & PTAG_MASK) != PTAG_OBJECT) return 0;
    const FuncExecMeta *fm = vm->funcs + id;
    uint8_t *cage = vm->cage_base;
    const uint8_t *cl = cage + (uint32_t)closure;
    if (*cl != CELL_CLOSURE || rd_u32(cl + OFF_HDR_EXTRA) != id ||
        rd_u32(cl + OFF_CL_MOD_ID) != vm->cur_module_id || !fm->code ||
        (fm->flags & FUNC_FLAG_CLASS_CTOR) || fm->init_kind != IBEX_MEMO_READ ||
        rd_u32(cl) >> 16 <= fm->init_data) return 0;
    uint32_t cell = rd_u32(cl + OFF_CL_UPVALS + 4u * fm->init_data);
    if ((cell & STAG_MASK) != STAG_CELL || cell == STAG_CELL ||
        cage[cell & ~STAG_MASK] != CELL_UPVAL_CELL) return 0;
    uint32_t sentinel = rd_u32(cage + (cell & ~STAG_MASK) + OFF_UPVAL_VALUE);

    uint8_t *obj = cage + (uint32_t)receiver;
    uint32_t meta = rd_u32(obj), shape = rd_u32(obj + OFF_HDR_EXTRA), cap = meta >> 16;
    if ((meta & (255u | FLAG_FROZEN | FLAG_IMMUTABLE_PROTO | FLAG_NON_EXTENSIBLE)) != CELL_OBJECT ||
        !shape) return 0;
    uint8_t *slots = obj + OFF_OBJ_SLOTS;
    uint32_t memo, store;
    if (!memo_inline_slot(fm->ics, shape, cap, &memo) ||
        !memo_inline_slot(fm->ics + 2, shape, cap, &store) || memo != store ||
        (sentinel & STAG_MASK) != STAG_SMI || rd_u32(slots + 4u * memo) != sentinel) return 0;

    // Resolve the child each time. A replacement can have the same shape.
    uint64_t method;
    if (!inline_pic_get_obj(vm, cage, receiver, fm->ics + 1, &method) ||
        (method & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *child = cage + (uint32_t)method;
    uint32_t kid = rd_u32(child + OFF_HDR_EXTRA);
    if (*child != CELL_CLOSURE || rd_u32(child + OFF_CL_MOD_ID) != vm->cur_module_id ||
        kid >= vm->num_funcs) return 0;
    const FuncExecMeta *leaf = vm->funcs + kid;
    if (!leaf->code || (leaf->flags & FUNC_FLAG_CLASS_CTOR) || leaf->init_kind != IBEX_READ_ADVANCE ||
        vm->reg_stack_end - (fp->regs + fp->num_regs) < leaf->num_regs + fm->num_regs) return 0;
    const Pic4 *ics = leaf->ics;
    uint32_t view, pos;
    if (!memo_inline_slot(ics, shape, cap, &view) ||
        !memo_inline_slot(ics + 2, shape, cap, &pos) ||
        !memo_inline_slot(ics + 4, shape, cap, &store) || pos != store) return 0;
    uint32_t ptr = rd_u32(slots + 4u * view), index = rd_u32(slots + 4u * pos);
    if (!ptr || (ptr & STAG_MASK) != STAG_OBJECT || cage[ptr] != CELL_OBJECT ||
        (index & STAG_MASK) != STAG_SMI || index > INT32_MAX - (leaf->init_data << 3)) return 0;
    uint64_t dv = PTAG_OBJECT | ptr, callee;
    if (!inline_pic_get_obj(vm, cage, dv, ics + 1, &callee) ||
        (callee & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *fn = cage + (uint32_t)callee;
    if (*fn != CELL_NATIVE_FN || rd_u32(fn + OFF_HDR_EXTRA) != BID_DATAVIEW_GET_UINT8 ||
        (rd_u32(fn) & FLAG_NF_BOUND_PTR) || rd_u32(fn + OFF_NF_BOUND_CAP)) return 0;

    // The ordinary helper checks the DataView shape and both extents.
    // From here the two SMI stores cannot allocate, throw or deopt.
    uint64_t offset = f64_to_u64((double)(index >> 3));
    if (!ibex_try_call_dataview_fast(vm, cage, BID_DATAVIEW_GET_UINT8, dv, &offset, 1u, out)) return 0;
    uint32_t next = index + (leaf->init_data << 3);
    uint32_t packed = ((uint32_t)u64_to_f64(*out) << 3) | STAG_SMI;
    memcpy(slots + 4u * pos, &next, 4);
    memcpy(slots + 4u * memo, &packed, 4);
    return 2;
}
