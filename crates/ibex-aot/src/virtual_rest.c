#ifndef IBEX_AOT_VIRTUAL_REST
#define IBEX_AOT_VIRTUAL_REST
/* @ref LLP 0037.000#87 — the verified roles from modules_rt/leaf.rs
 * describe bytecode, never the identity of a captured function. */
/* @ref LLP 0037.000#219 — use the VM ABI tags for all three roles. */

IBEX_ALWAYS_INLINE const FuncExecMeta *vr_role(const VmState *vm, uint64_t cv, uint8_t role) {
    if (!WL_TAG(cv, PTAG_OBJECT)) return NULL;
    const uint8_t *cl = vm->cage_base + (uint32_t)cv;
    if (*cl != CELL_CLOSURE || rd_u32(cl + OFF_CL_MOD_ID) != vm->cur_module_id) return NULL;
    uint32_t id = rd_u32(cl + OFF_HDR_EXTRA);
    if (id >= vm->num_funcs) return NULL;
    const FuncExecMeta *f = vm->funcs + id;
    return f->code && f->init_kind == role && !(f->flags & FUNC_FLAG_CLASS_CTOR) ? f : NULL;
}

IBEX_ALWAYS_INLINE int vr_is_array(const VmState *vm, const uint8_t *cage, const Pic4 *ic) {
    uint64_t owner, method;
    WL_REQUIRE(inline_pic_get_own_props(cage, vm->global_obj, ic, &owner) &&
        WL_TAG(owner, PTAG_OBJECT) && cage[(uint32_t)owner] == CELL_NATIVE_FN);
    uint32_t props = rd_u32(cage + (uint32_t)owner + OFF_NF_PROPS);
    return props && inline_pic_get_own_props(cage, props, ic + 1, &method) &&
        wl_builtin(cage, method, BID_ARRAY_IS_ARRAY);
}

/* The selector and the selected closure reuse the same register window.
 * Resolve the live call and apply methods even on a previously seen receiver. */
IBEX_ALWAYS_INLINE int vr_forward(const VmState *vm, const FuncExecMeta *f, uint64_t closure,
    uint64_t array, size_t space) {
    const uint8_t *cage = vm->cage_base;
    WL_REQUIRE(f->init_kind == IBEX_REST_APPLY && f->code && space >= f->num_regs &&
        !vm->gc_stress && (uint64_t)vm->nursery_ptr + 48u <= vm->nursery_end &&
        WL_TAG(array, PTAG_OBJECT) && cage[(uint32_t)array] == CELL_ARRAY);
    space -= f->num_regs;
    const uint8_t *cl = cage + (uint32_t)closure;
    uint32_t idx = (uint8_t)f->init_data;
    WL_REQUIRE(idx < (rd_u32(cl) >> 16));
    uint32_t sv = rd_u32(cl + OFF_CL_UPVALS + 4u * idx);
    WL_REQUIRE(sv && (sv & STAG_MASK) == STAG_OBJECT);
    uint64_t selector = PTAG_OBJECT | sv, method, target;
    const FuncExecMeta *select = vr_role(vm, selector, IBEX_ARRAY_RETURN);
    WL_REQUIRE(select && space >= select->num_regs &&
        inline_pic_get_obj(vm, cage, selector, f->ics, &method) &&
        wl_builtin(cage, method, BID_FUNCTION_CALL) && vr_is_array(vm, cage, select->ics));
    const uint8_t *sel = cage + sv;
    idx = (uint8_t)select->init_data;
    WL_REQUIRE(idx < (rd_u32(sel) >> 16));
    uint32_t box = rd_u32(sel + OFF_CL_UPVALS + 4u * idx);
    WL_REQUIRE(box && (box & STAG_MASK) == STAG_OBJECT && cage[box] == CELL_ARRAY &&
        wl_index(cage, PTAG_OBJECT | box, select->init_data >> 8, &target));
    const FuncExecMeta *child = vr_role(vm, target, IBEX_RELATIVE_INDEX);
    return child && space >= child->num_regs &&
        inline_pic_get_obj(vm, cage, target, f->ics + 1, &method) &&
        wl_builtin(cage, method, BID_FUNCTION_APPLY);
}

IBEX_ALWAYS_INLINE int vr_relative(const uint8_t *cage, uint64_t array, double offset, uint64_t *out) {
    double i = offset < 0 ? rd_u32(cage + (uint32_t)array + OFF_HDR_EXTRA) + offset : offset;
    return i >= 0 && i <= UINT32_MAX && (uint32_t)i == i && wl_index(cage, array, (uint32_t)i, out);
}

/* The caller has already checked closure kind, module, ID and binding. */
static __attribute__((noinline)) int vr_read(const VmState *vm, const CallFrame *fp,
    uint64_t closure, uint64_t mode, uint64_t array, uint64_t index, uint64_t *out) {
    uint32_t packed;
    WL_REQUIRE(mode < FIRST_TAG_BITS && index < FIRST_TAG_BITS && pack_sv_noalloc(index, &packed) &&
        vm->frames_end - fp > 2 && vm->aot_depth + 2u <= IBEX_AOT_MAX_DEPTH);
    const FuncExecMeta *f = vm->funcs + rd_u32(vm->cage_base + (uint32_t)closure + OFF_HDR_EXTRA);
    return vr_forward(vm, f, closure, array, vm->reg_stack_end - (fp->regs + fp->num_regs)) &&
        vr_relative(vm->cage_base, array, u64_to_f64(index), out);
}

IBEX_ALWAYS_INLINE uint64_t vr_capture(const uint8_t *cage, uint64_t closure, uint8_t index) {
    const uint8_t *cl = cage + (uint32_t)closure;
    WL_REQUIRE(index < (rd_u32(cl) >> 16));
    uint32_t sv = rd_u32(cl + OFF_CL_UPVALS + 4u * index);
    WL_REQUIRE((sv & STAG_MASK) == STAG_CELL);
    uint32_t cell = sv & ~STAG_MASK;
    WL_REQUIRE(cell && cage[cell] == CELL_UPVAL_CELL);
    return unpack_sv(cage, rd_u32(cage + cell + OFF_UPVAL_VALUE));
}
#endif
