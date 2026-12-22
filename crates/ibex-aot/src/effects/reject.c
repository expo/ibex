#ifndef IBEX_REJECT_PREFIX
#define IBEX_REJECT_PREFIX
/* @ref LLP 0037.000#64 — skip an entire child only on a nonobserving return.
 * Nothing before commit can call JavaScript, allocate, throw, or charge fuel. */
static inline uint32_t ibex_reject_prefix(VmState *vm, CallFrame *fp, uint64_t obj, uint32_t budget,
    uint32_t id, uint32_t slots, uint16_t a, uint16_t b, uint8_t i, uint8_t j, uint8_t k,
    uint32_t sid, const uint8_t *prefix, uint32_t n) {
    const uint8_t *cage = vm->cage_base;
    uint64_t *base = fp->regs + fp->num_regs;
    const FuncExecMeta *f = vm->funcs + id;
    if ((obj & PTAG_MASK) != PTAG_OBJECT || !f->code || !f->aot_fn ||
        budget <= 1u || vm->aot_depth >= IBEX_AOT_MAX_DEPTH ||
        vm->reg_stack_end - base < slots || !vm->mod_strings[sid]) return 0;
    uint32_t ticks = 1;
    uint64_t node, value, method;
    int hit = ibex_aot_compact_get_by_id(vm, cage, obj, a, f->ics + i, &node);
    if (hit == 2) {
        if ((node & PTAG_MASK) != PTAG_OBJECT || cage[(uint32_t)node] != CELL_CLOSURE ||
            vm->aot_depth + 4u > IBEX_AOT_MAX_DEPTH) return 0;
        const uint8_t *fn = cage + (uint32_t)node;
        uint32_t getter = rd_u32(fn + OFF_HDR_EXTRA);
        if (rd_u32(fn + OFF_CL_MOD_ID) != vm->cur_module_id ||
            getter >= vm->num_funcs || vm->funcs[getter].init_kind != IBEX_RELATIVE_GETTER) return 0;
        /* The pure getter needs only the bounds of the virtual child's window. */
        CallFrame *window = fp + 1;
        window->regs = base; window->num_regs = slots;
        uint32_t cost = ibex_aot_try_checked_method(vm, window, node, obj, ETAG_UNDEFINED, getter, budget - 1u, &node);
        if (!cost) return 0;
        ticks += cost;
    } else if (hit != 1) return 0;
    if ((node & PTAG_MASK) != PTAG_OBJECT ||
        ibex_aot_compact_get_by_id(vm, cage, node, b, f->ics + j, &value) != 1 ||
        (value & PTAG_MASK) != PTAG_STRING ||
        !inline_pic_get_proto_synth(vm, cage, SYNTH_SHAPE_STRING, f->ics + k, &method) ||
        (method & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *native = cage + (uint32_t)method;
    if (*native != CELL_NATIVE_FN || (rd_u32(native) & FLAG_NF_BOUND_PTR) ||
        rd_u32(native + OFF_HDR_EXTRA) != BID_STRING_STARTS_WITH ||
        rd_u32(native + OFF_NF_BOUND_CAP)) return 0;
    const uint8_t *s = cage + (uint32_t)value;
    if ((rd_u32(s) & (0xffu | FLAG_TWO_BYTE)) != CELL_STRING_INLINE) return 0;
    return (rd_u32(s + OFF_STR_INLINE_BYTE_LEN) < n ||
        memcmp(s + OFF_STR_INLINE_DATA, prefix, n)) ? ticks : 0;
}
#endif
