#ifndef IBEX_AOT_PORTABLE_PATHS
#define IBEX_AOT_PORTABLE_PATHS
/* @ref LLP 0037.000.000#4 — the path owns no live native addresses when
 * execution returns to bytecode. Each callee has already paid its tick. */
static __attribute__((noinline,cold,unused)) int32_t
ib4_resume(VmState *vm, CallFrame *base, unsigned depth, uint64_t *result) {
    int32_t status;
    vm->aot_depth += depth;
    do {
        CallFrame *frame = base + depth;
        vm->fp = frame;
        status = ibex_aot_finish_interpreted(vm, result);
        if (status != DISPATCH_OK) {
            vm->aot_depth -= depth;
            if (status != DISPATCH_BUDGET) vm->fp = base;
            return status;
        }
        --vm->aot_depth;
        if (--depth == 0) break;
        /* Resume the pending parent after the call, even if its
         * destination overlaps the closure, receiver or an argument. */
        frame->saved_regs[frame->dst_reg] = *result;
        vm->cur_ip = frame->saved_ip;
    } while (1);
    vm->fp = base;
    return DISPATCH_OK;
}

IBEX_ALWAYS_INLINE int ib4_closure(VmState *vm, uint64_t value, uint32_t id, IbexAotFn expected) {
    if ((value & PTAG_MASK) != PTAG_OBJECT || !(uint32_t)value) return 0;
    const uint8_t *cl = vm->cage_base + (uint32_t)value;
    return *cl == CELL_CLOSURE && rd_u32(cl + OFF_HDR_EXTRA) == id &&
        rd_u32(cl + OFF_CL_MOD_ID) == vm->cur_module_id &&
        vm->funcs[id].aot_fn == expected && vm->funcs[id].code;
}

IBEX_ALWAYS_INLINE int ib4_native(VmState *vm, uint64_t value, uint64_t receiver,
                                  const uint64_t *args, uint32_t argc, uint32_t expected, uint64_t *out) {
    if ((value & PTAG_MASK) != PTAG_OBJECT || !(uint32_t)value) return 0;
    const uint8_t *cl = vm->cage_base + (uint32_t)value;
    if (*cl != CELL_NATIVE_FN || (rd_u32(cl) & FLAG_NF_BOUND_PTR) ||
        rd_u32(cl + OFF_NF_BOUND_CAP)) return 0;
    uint32_t bid = rd_u32(cl + OFF_HDR_EXTRA);
    if (expected && bid!=expected) return 0;
    /* @ref LLP 0037.000.000#3 — only operations that cannot edit an
     * ordinary object's layout, dispatch callbacks or incur an extra
     * fuel charge may execute with a private logical stack. */
    if (bid >= BID_DATAVIEW_GET_INT8 && bid <= BID_DATAVIEW_GET_FLOAT64 && argc == 1)
        return ibex_try_call_dataview_fast(vm, vm->cage_base, bid, receiver, args, argc, out);
    if ((bid>=BID_MATH_ABS && bid<=BID_MATH_CLZ32) || bid==BID_ARRAY_PUSH ||
        bid==BID_STRING_SLICE || bid==BID_STRING_INDEX_OF || bid==BID_STRING_STARTS_WITH ||
        bid==BID_STRING_CHAR_AT || bid==BID_STRING_CHAR_CODE_AT)
        return ibex_try_call_native_fast(vm, vm->cage_base, bid, receiver, args, argc, out);
    return 0;
}

/* @ref LLP 0037.000.000#3 — use the VM nursery path after resolving
 * the actual constructor. A miss has neither allocated nor run guest code. */
IBEX_ALWAYS_INLINE int ib4_array(VmState *vm, uint8_t *c, uint64_t fn,
                                  const uint64_t *args, unsigned argc, uint64_t *out) {
    if (!vm->array_ctor || fn != (PTAG_OBJECT | vm->array_ctor)) return 0;
    const uint8_t *ctor = c + vm->array_ctor;
    if (*ctor != CELL_NATIVE_FN || rd_u32(ctor + OFF_HDR_EXTRA) != BID_ARRAY_CTOR ||
        (rd_u32(ctor) & FLAG_NF_BOUND_PTR) || rd_u32(ctor + OFF_NF_BOUND_CAP)) return 0;
    return inline_try_array_ctor_fast(vm, c, args, argc, out);
}

IBEX_ALWAYS_INLINE int ib4_equal(VmState *vm, uint64_t a, uint64_t b) {
    if (a < FIRST_TAG_BITS || b < FIRST_TAG_BITS) return u64_to_f64(a) == u64_to_f64(b);
    if (a == b) return 1;
    if (((a ^ b) & PTAG_MASK) != 0) return 0;
    if ((a & PTAG_MASK) == PTAG_STRING) {
        const uint8_t *c=vm->cage_base;
        if (rd_u32(c+(uint32_t)a+OFF_HDR_EXTRA)!=rd_u32(c+(uint32_t)b+OFF_HDR_EXTRA)) return 0;
        return inline_str_strict_eq(vm, c, a, b);
    }
    if ((a & PTAG_MASK) == PTAG_BIGINT) return ibex_slow_strict_eq(vm, a, b);
    return 0;
}

IBEX_ALWAYS_INLINE int ib4_length(const uint8_t *cage, uint64_t obj, uint64_t *out) {
    if ((obj & PTAG_MASK) != PTAG_STRING &&
        ((obj & PTAG_MASK) != PTAG_OBJECT || cage[(uint32_t)obj] != CELL_ARRAY)) return 0;
    *out = f64_to_u64((double)rd_u32(cage + (uint32_t)obj + OFF_HDR_EXTRA));
    return 1;
}

/* Probe plain data or a prototype method. Resolve an accessor only in
 * ordinary dispatch. A cold miss must not have invoked guest code. */
IBEX_ALWAYS_INLINE int ib4_read(VmState *vm, uint64_t val, uint16_t atom,
                                const Pic4 *pic, uint64_t *out) {
    const uint8_t *cage = vm->cage_base;
    if ((val & PTAG_MASK) == PTAG_OBJECT) {
        const uint8_t *o = cage + (uint32_t)val;
        const PicEntry *e = pic->entries;
        if (*o == CELL_OBJECT && e->shape_id && e->shape_id == rd_u32(o + OFF_HDR_EXTRA)) {
            uint32_t kind = (uint8_t)e->kind_epoch;
            uint32_t slot = e->slot;
            if (kind == PIC_OWN_INLINE || kind == PIC_OWN_OVERFLOW) {
                // The same shape can occur at a different inline capacity.
                // Resolve the logical slot against this receiver's storage.
                if (kind == PIC_OWN_OVERFLOW) slot += e->aux_u32;
                return inline_read_own_slot(cage, o, rd_u32(o) >> 16, slot, out);
            }
            if (kind == PIC_PROTO_INLINE && (e->kind_epoch >> 8) == (vm->proto_epoch & 0xffffffu)) {
                *out = unpack_sv(cage, rd_u32(cage + e->aux_u32 + OFF_OBJ_SLOTS + slot * 4u));
                return 1;
            }
        }
    }
    return ibex_aot_compact_get_by_id(vm, cage, val, atom, pic, out) == 1;
}

/* Only a put IC populated by this bytecode store proves writability.
 * Keep the barrier on the containing cell, including overflow storage. */
IBEX_ALWAYS_INLINE int ib4_write(VmState *vm, uint8_t *c, uint64_t obj,
                                 uint64_t value, uint16_t atom, const Pic4 *pic) {
    if ((obj & PTAG_MASK) != PTAG_OBJECT) return 0;
    uint32_t off = (uint32_t)obj;
    const uint8_t *o = c + off;
    const PicEntry *e = pic->entries;
    uint32_t meta = rd_u32(o), cap = meta >> 16;
    if ((meta & (255u | FLAG_FROZEN | FLAG_IMMUTABLE_PROTO | FLAG_NON_EXTENSIBLE)) == CELL_OBJECT &&
        e->shape_id && e->shape_id == rd_u32(o + OFF_HDR_EXTRA)) {
        uint32_t slot = e->slot;
        uint8_t kind = (uint8_t)e->kind_epoch;
        if (kind == PIC_OWN_INLINE || kind == PIC_OWN_OVERFLOW) {
            if (kind == PIC_OWN_OVERFLOW) slot += e->aux_u32;
            if (slot < cap)
                return aot_store_slot(vm, c, off, OFF_OBJ_SLOTS + 4u * slot, value);
            uint32_t ov = rd_u32(o + OFF_OBJ_OVERFLOW);
            if (ov && slot - cap < rd_u32(c + ov + OFF_SVA_LEN))
                return aot_store_slot(vm, c, ov, OFF_SVA_SLOTS + 4u * (slot - cap), value);
        }
    }
    return ibex_aot_compact_put_by_id(vm, c, obj, value, atom, pic);
}

IBEX_ALWAYS_INLINE int ib4_index(VmState *vm, uint8_t *c, uint64_t obj,
                                 uint64_t key, uint64_t *out) {
    if ((obj & PTAG_MASK) == PTAG_OBJECT && key < UINT64_C(0x41e0000000000000)) {
        const uint8_t *o = c + (uint32_t)obj;
        uint32_t m = rd_u32(o), idx = (uint32_t)u64_to_f64(key);
        if ((uint8_t)m == CELL_ARRAY && (m >> 16) != 0u &&
            (double)idx == u64_to_f64(key) && idx < rd_u32(o + OFF_HDR_EXTRA)) {
            uint32_t storage = rd_u32(o + 12);
            if (storage && idx < rd_u32(c + storage + OFF_SVA_LEN)) {
                uint32_t sv = rd_u32(c + storage + OFF_SVA_SLOTS + 4u * idx);
                if (sv != SV_EMPTY) {
                    *out = unpack_sv(c, sv);
                    return 1;
                }
            }
        }
    }
    return ibex_aot_compact_get_by_val(vm, c, obj, key, out) == 1;
}
#endif
