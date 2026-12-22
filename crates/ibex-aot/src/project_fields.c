#ifndef IBEX_AOT_PROJECT_FIELDS
#define IBEX_AOT_PROJECT_FIELDS

/* @ref LLP 0037.000#66 — validate a whole enumeration before changing a fresh object. */
static int ibex_aot_projection_builtin(const uint8_t *cage, uint64_t value, uint32_t bid) {
    if ((value & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *fn = cage + (uint32_t)value;
    return fn[0] == CELL_NATIVE_FN && !(rd_u32(fn) & FLAG_NF_BOUND_PTR) &&
        !rd_u32(fn + OFF_NF_BOUND_CAP) && rd_u32(fn + OFF_HDR_EXTRA) == bid;
}

/* Require a raw view so equality never enters the slow string path. */
static int ibex_aot_projection_string(VmState *vm, const uint8_t *cage, uint32_t ptr) {
    const uint8_t *str = cage + ptr, *data;
    uint32_t len, bytes;
    return ptr && str_raw_view(vm, cage, str, rd_u32(str), &data, &len, &bytes);
}

/* @ref LLP 0037.000#102 — use a current own data slot for all three
   questions. Nothing observed here survives the next guest operation. */
static int ibex_aot_read_owned(
    VmState *vm, uint8_t *cage, uint64_t source, uint64_t key,
    uint64_t predicate, uint16_t atom, const Pic4 *pic, uint64_t *value
) {
    if (vm->gc_stress || (source & PTAG_MASK) != PTAG_OBJECT || (key & PTAG_MASK) != PTAG_STRING) return 0;
    const uint8_t *obj = cage + (uint32_t)source;
    if (*obj != CELL_OBJECT) return 0;
    uint32_t shape = rd_u32(obj + OFF_HDR_EXTRA);
    uint64_t method;
    if (!shape || !ibex_aot_projection_builtin(cage, predicate, BID_OBJECT_PROTO_HAS_OWN) ||
        !aot_get_callee(vm, cage, predicate, atom, pic, &method) ||
        !ibex_aot_projection_builtin(cage, method, BID_FUNCTION_CALL)) return 0;
    const ByValEntry *entry = inline_by_val_lookup_2way(vm, cage, vm->by_val_get, shape, (uint32_t)key);
    if (!entry || (entry->slot_kind >> 24) != PIC_OWN_INLINE) return 0;
    uint32_t slot = entry->slot_kind & 0xffffffu;
    if (slot >= rd_u32(obj) >> 16) return 0;
    uint32_t sv = rd_u32(obj + OFF_OBJ_SLOTS + 4u * slot);
    if (sv == SV_EMPTY) return 0;
    *value = unpack_sv(cage, sv);
    return 1;
}

static int ibex_aot_project_fields(
    VmState *vm, uint8_t *cage, uint64_t source, uint64_t output, uint64_t predicate,
    int32_t index, uint16_t atom, const Pic4 *pic, const uint32_t *skips, uint32_t skip_count,
    uint32_t *budget
) {
    if (vm->gc_stress || (source & PTAG_MASK) != PTAG_OBJECT || (output & PTAG_MASK) != PTAG_OBJECT ||
        source == output || vm->nursery_ptr > vm->nursery_end || vm->nursery_end - vm->nursery_ptr < 104u) return 0;
    const uint8_t *src = cage + (uint32_t)source;
    uint8_t *dst = cage + (uint32_t)output;
    uint32_t sm = rd_u32(src), dm = rd_u32(dst);
    if ((uint8_t)sm != CELL_OBJECT || (dm & (0xffu | FLAG_FROZEN)) != CELL_OBJECT ||
        rd_u32(dst + OFF_OBJ_PROTO) != vm->object_proto) return 0;
    uint32_t proto = rd_u32(src + OFF_OBJ_PROTO);
    if (proto && (proto != vm->object_proto || vm->for_in_clean_epoch != vm->proto_epoch)) return 0;
    uint32_t shape = rd_u32(src + OFF_HDR_EXTRA), next = rd_u32(dst + OFF_HDR_EXTRA);
    const ForInCacheEntry *keys = &vm->for_in_cache[shape & 255u];
    if (!shape || next != vm->empty_shape_id || keys->shape_id != shape || keys->count > 16u) return 0;
    uint32_t n = keys->count;
    if (!n) return 1;

    /* Neither of the native builtins pushes a guest frame. One unit must
       remain after the n-1 taken backedges. A tight grant uses the real loop. */
    if (*budget < n) return 0;
    uint64_t method;
    if (index >= 0 && ibex_aot_compact_get_by_val(vm, cage, predicate, f64_to_u64((double)index), &predicate) != 1) return 0;
    if (!ibex_aot_projection_builtin(cage, predicate, BID_OBJECT_PROTO_HAS_OWN) ||
        ibex_aot_compact_get_by_id(vm, cage, predicate, atom, pic, &method) != 1 ||
        !ibex_aot_projection_builtin(cage, method, BID_FUNCTION_CALL)) return 0;
    for (uint32_t j = 0; j < skip_count; ++j) {
        if (!ibex_aot_projection_string(vm, cage, skips[j])) return 0;
    }

    uint32_t values[16], slots[16], copied = 0;
    for (uint32_t i = 0; i < n; ++i) {
        uint32_t key = keys->keys[i], ptr = key & ~7u;
        if ((key & STAG_MASK) != STAG_STRING || !ibex_aot_projection_string(vm, cage, ptr)) return 0;
        uint32_t j = 0;
        while (j < skip_count && !inline_str_strict_eq(vm, cage, PTAG_STRING | ptr, PTAG_STRING | skips[j])) ++j;
        if (j < skip_count) continue;

        /* Each entry uses the same key, shape and slot checks as the compact
           helpers. Prototype mutation clears the ByVal transition cache. */
        const ByValEntry *read = inline_by_val_lookup_2way(vm, cage, vm->by_val_get, shape, ptr);
        const ByValEntry *write = inline_by_val_lookup_2way(vm, cage, vm->by_val_put, next, ptr);
        if (!read || (read->slot_kind >> 24) != PIC_OWN_INLINE ||
            !write || (write->slot_kind >> 24) != PIC_ADD_INLINE || !write->new_shape_id) return 0;
        uint32_t from = read->slot_kind & 0x00ffffffu, to = write->slot_kind & 0x007fffffu;
        if (from >= (sm >> 16) || to >= (dm >> 16)) return 0;
        uint32_t value = rd_u32(src + OFF_OBJ_SLOTS + 4u * from);
        if (value == SV_EMPTY || (value & STAG_MASK) == STAG_BOXED_DOUBLE) return 0;
        values[copied] = value;
        slots[copied++] = to;
        next = write->new_shape_id;
    }

    *budget -= n - 1u;
    for (uint32_t i = 0; i < copied; ++i) {
        memcpy(dst + OFF_OBJ_SLOTS + 4u * slots[i], values + i, 4);
        check_write_barrier(vm, cage, (uint32_t)output, values[i]);
    }
    memcpy(dst + OFF_HDR_EXTRA, &next, 4);
    return 1;
}
#endif
