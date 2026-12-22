
#ifndef IBEX_SEARCH
#define IBEX_SEARCH
/* No allocation, property hooks or writes. Retry the original call on
 * a hole, proxy, changed binding or the first needed budget refill. */
static inline int ibex_aot_search(
    VmState *vm, CallFrame *fp, uint64_t receiver, uint64_t closure, uint64_t rank,
    uint32_t id, IbexAotFn entry, unsigned array_ic, unsigned global_ic, unsigned predicate_ic,
    int32_t stride, uint32_t budget, uint64_t *out
) {
    if (budget <= 1 || vm->gc_stress || vm->aot_depth >= IBEX_AOT_MAX_DEPTH ||
        fp + 1 >= vm->frames_end || (closure & PTAG_MASK) != PTAG_OBJECT ||
        (receiver & PTAG_MASK) != PTAG_OBJECT || rank >= FIRST_TAG_BITS) return 0;
    const uint8_t *cage = vm->cage_base, *cl = cage + (uint32_t)closure;
    const FuncExecMeta *f = vm->funcs + id;
    if (*cl != CELL_CLOSURE || rd_u32(cl + OFF_HDR_EXTRA) != id ||
        rd_u32(cl + OFF_CL_MOD_ID) != vm->cur_module_id || !f->code || f->aot_fn != entry ||
        vm->reg_stack_end - (fp->regs + fp->num_regs) < f->num_regs ||
        cage[(uint32_t)receiver] != CELL_OBJECT) return 0;
    uint64_t list, owner, method;
    if (!inline_pic_get_own_props(cage, (uint32_t)receiver, f->ics + array_ic, &list) ||
        (list & PTAG_MASK) != PTAG_OBJECT ||
        !inline_pic_get_own_props(cage, vm->global_obj, f->ics + global_ic, &owner) ||
        (owner & PTAG_MASK) != PTAG_OBJECT || cage[(uint32_t)owner] != CELL_NATIVE_FN) return 0;
    uint32_t props = rd_u32(cage + (uint32_t)owner + OFF_NF_PROPS);
    if (!props || !inline_pic_get_own_props(cage, props, f->ics + predicate_ic, &method) ||
        (method & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *fn = cage + (uint32_t)method;
    if ((rd_u32(fn) & (255u | FLAG_NF_BOUND_PTR)) != CELL_NATIVE_FN ||
        rd_u32(fn + OFF_NF_BOUND_CAP) || rd_u32(fn + OFF_HDR_EXTRA) != BID_ARRAY_IS_ARRAY) return 0;

    const uint8_t *ar = cage + (uint32_t)list;
    uint32_t header = rd_u32(ar);
    if ((header & (255u | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY || header >> 16 != 1u ||
        rd_u32(ar + OFF_ARR_PROPS) || rd_u32(ar + OFF_ARR_PROTO) != vm->array_proto) return 0;
    uint32_t n = rd_u32(ar + OFF_HDR_EXTRA), st = rd_u32(ar + OFF_ARR_STORAGE);
    if (!st || cage[st] != CELL_SV_ARRAY || n > INT32_MAX ||
        n > rd_u32(cage + st + OFF_SVA_LEN) || n > rd_u32(cage + st + OFF_HDR_EXTRA)) return 0;
    const uint8_t *items = cage + st + OFF_SVA_SLOTS;
    double left = u64_to_f64(rank);
    uint64_t answer = ETAG_NULL;
    --budget;
    for (int32_t i = (int32_t)n - 1; i >= 0; i -= stride) {
        uint32_t v = rd_u32(items + (size_t)i * 4);
        if (v == SV_EMPTY) return 0;
        uint64_t value = unpack_sv(cage, v), test;
        if (!inline_try_array_is_array(vm, cage, value, &test)) return 0;
        if (test == ETAG_FALSE && (left -= 1.0) < 0.0) {
            answer = value;
            break;
        }
        if (!--budget) return 0;
    }
    vm->fuel_budget_left = budget;
    *out = answer;
    return 1;
}
#endif
