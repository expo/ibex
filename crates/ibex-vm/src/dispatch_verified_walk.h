#if defined(__aarch64__) && defined(__APPLE__) && !defined(IBEX_JIT)
/* @ref LLP 0037.000#12 — modules_rt/nullish.rs proves the no-call path.
 * Only literal null / undefined slots qualify. Holes can invoke getters.
 * The caller has loaded length and will continue at the next comparison. */
static uint32_t ibex_skip_nullish(const uint8_t *cage, const FuncExecMeta *f, uint64_t *regs,
                           uint32_t limit, uint32_t budget) {
    uint32_t pcs = f->init_data;
    const uint8_t *header = f->code + (uint8_t)pcs;
    const uint8_t *left = f->code + (uint8_t)(pcs >> 8);
    const uint8_t *right = f->code + (uint8_t)(pcs >> 16);
    const uint8_t *tail = f->code + (pcs >> 24);
    uint8_t index = left[3], token = tail[OP_LEN_LOAD_UNDEF + 2];
    uint32_t start;
    if (budget <= 1u || limit > INT32_MAX || regs[token] == ETAG_UNDEFINED ||
        regs[index] >= UINT64_C(0x41e0000000000000) ||
        !decode_nonnegative_index(u64_to_f64(regs[index]), &start) || start >= limit) return 0;
    const uint32_t *mask = scan_value_slots(cage, regs[left[2]], limit);
    const uint32_t *values = scan_value_slots(cage, regs[right[2]], limit);
    if (!mask || !values) return 0;
    if (limit - start >= budget) limit = start + budget - 1u;
    uint32_t i = start;
    while (i < limit && mask[i] == SV_NULL && values[i] == SV_UNDEFINED) ++i;
    if (i == start) return 0;
    /* Reproduce all temporaries and the next GetLength, including aliases. */
    uint64_t length = regs[header[1]];
    regs[left[1]] = ETAG_NULL;
    regs[left[OP_LEN_GET_BY_VAL + 1]] = ETAG_NULL;
    regs[right[1]] = ETAG_UNDEFINED;
    regs[tail[1]] = ETAG_UNDEFINED;
    regs[index] = f64_to_u64((double)i);
    regs[header[1]] = length;
    return i - start;
}

/* @ref LLP 0037.000#15 — modules_rt/append.rs verified both register
 * flow and the exact encodings. Re-read the current method every time. */
static uint32_t ibex_append_loop(VmState *vm, CallFrame *fp, const uint8_t *header, uint32_t plan) {
    const uint8_t *get = header + (uint8_t)(plan >> 16);
    const uint8_t *elem = get + (*get == OP_GET_BY_ID8 ? OP_LEN_GET_BY_ID8 : OP_LEN_GET_BY_ID);
    const uint8_t *call = elem + OP_LEN_GET_BY_VAL;
    uint8_t array = header[2], index = elem[3], len = header[1], skip = plan >> 24;
    uint8_t recv = get[2], callee = get[1], arg = elem[1], out = call[1];
    uint16_t atom = *get == OP_GET_BY_ID8 ? get[3] : rd_u16(get + 3);
    uint8_t ic = elem[-1];
    uint64_t *regs = fp->regs;
    uint8_t *cage = vm->cage_base;
    if (vm->fuel_budget_left <= 2u || vm->gc_stress || fp + 1 >= vm->frames_end ||
        (regs[array] & PTAG_MASK) != PTAG_OBJECT || regs[index] >= UINT64_C(0x41e0000000000000)) return 0;
    uint32_t i;
    if (!decode_nonnegative_index(u64_to_f64(regs[index]), &i)) return 0;
    const uint8_t *arr = cage + (uint32_t)regs[array];
    uint32_t length = rd_u32(arr + OFF_HDR_EXTRA);
    if (length > INT32_MAX || length <= i + skip) return 0;
    const uint32_t *slots = scan_value_slots(cage, regs[array], length);
    if (!slots || (slots[i] & STAG_MASK) != STAG_STRING) return 0;
    uint64_t method;
    const Pic4 *pic = vm->funcs[fp->fn_id].ics + ic;
    if (ibex_aot_compact_get_by_id(vm, cage, regs[recv], atom, pic, &method) != 1 ||
        (method & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *cl = cage + (uint32_t)method;
    if (*cl != CELL_CLOSURE || rd_u32(cl + OFF_CL_MOD_ID) != vm->cur_module_id) return 0;
    uint32_t child = rd_u32(cl + OFF_HDR_EXTRA);
    if (child >= vm->num_funcs) return 0;
    const FuncExecMeta *leaf = vm->funcs + child;
    if (leaf->init_kind != IBEX_APPEND_LEAF || leaf->aot_fn) return 0;
    uint8_t capture = leaf->init_data;
    uint32_t code = leaf->init_data >> 8;
    uint64_t result = code == 1 ? ETAG_TRUE : code == 2 ? ETAG_FALSE : ETAG_UNDEFINED;
    if (!vm->funcs[child].code || (rd_u32(cl) >> 16) <= capture ||
        vm->reg_stack_end - regs < fp->num_regs + vm->funcs[child].num_regs) return 0;
    uint32_t cell = rd_u32(cl + OFF_CL_UPVALS + capture * 4u);
    if ((cell & STAG_MASK) != STAG_CELL) return 0;
    cell &= ~STAG_MASK;
    if (!cell || cage[cell] != CELL_UPVAL_CELL) return 0;
    uint32_t sv = rd_u32(cage + cell + OFF_UPVAL_VALUE);
    if ((sv & STAG_MASK) != STAG_STRING) return 0;
    /* @ref LLP 0037.000#15 — the first young reference from an old cell
     * must take the ordinary store. No barrier slow call can then occur
     * between a successful append and publishing the continuation. */
    if ((cell - vm->nursery_start) >= vm->nursery_size &&
        !(rd_u32(cage + cell) & FLAG_REMEMBERED)) return 0;

    uint64_t value;
    uint32_t limit = length - skip;
    uint32_t n = append_strings(vm, cage, unpack_sv(cage, sv), slots + i, &value, limit - i);
    if (!n) return 0;
    /* No collection or guest code can observe the omitted calls. Commit
     * only the last string, including the barrier, and replay register
     * writes in bytecode order since the temporary registers may alias. */
    sv = (uint32_t)value | STAG_STRING;
    memcpy(cage + cell + OFF_UPVAL_VALUE, &sv, 4);
    check_write_barrier(vm, cage, cell, sv);
    vm->fuel_budget_left--;
    if (vm->status != DISPATCH_OK) return 0;
    i += n;
    regs[len] = f64_to_u64((double)limit);
    regs[callee] = method;
    regs[arg] = unpack_sv(cage, slots[i - 1u]);
    regs[out] = result;
    /* The dispatcher continues just after GetLength. Pay the backedge
     * and reproduce that read, even when the destination aliases a temp. */
    vm->fuel_budget_left--;
    regs[len] = f64_to_u64((double)length);
    regs[index] = f64_to_u64((double)i);
    return 1;
}

/* Return ticks consumed. Both paths leave at least one tick and continue
 * immediately after the verified GetLength, including on an empty scan. */
uint32_t ibex_skip_verified(VmState *vm, CallFrame *fp, const FuncExecMeta *fm,
                            uint32_t len, uint32_t budget) {
    if (fm->init_kind == IBEX_NULLISH_SCAN)
        return ibex_skip_nullish(vm->cage_base, fm, fp->regs, len, budget);
    if (fm->init_kind != IBEX_APPEND_LOOP || budget <= 2u || vm->status != DISPATCH_OK) return 0;
    vm->fuel_budget_left = budget;
    ibex_append_loop(vm, fp, fm->code + (uint16_t)fm->init_data, fm->init_data);
    return budget - vm->fuel_budget_left;
}
#endif
