#ifndef IBEX_DISPATCH_HOST_LEAF_H
#define IBEX_DISPATCH_HOST_LEAF_H

enum { HOST_LEAF_SAME = 1, HOST_LEAF_CAPTURED = 2, HOST_LEAF_NUMBER = 1 << 15 };
extern int ibex_host_leaf(VmState *, uint32_t leaf, uint64_t receiver, const uint64_t *args, uint32_t argc, uint64_t *out);

/* Read or write one number of a byte view. The aux bits are in `host_leaf.rs`.
 * Decline offsets, values and views that need the shim's checks.
 * @ref LLP 0019.003#32-binary-data — a miss leaves the call intact for the JavaScript method. */
static __attribute__((noinline)) int host_leaf_number(
    const VmState *vm, const uint8_t *cage, uint32_t aux, uint64_t receiver,
    const uint64_t *args, uint32_t argc, uint64_t *out
) {
    static const double low[] = {-128, 0, -32768, 0, -2147483648.0, 0};
    static const double high[] = {127, 255, 32767, 65535, 2147483647.0, 4294967295.0};
    uint32_t k = aux & 7u, width = dataview_width(k), write = (aux >> 4) & 1u, idx, cap;
    if ((receiver & PTAG_MASK) != PTAG_OBJECT ||
        !dataview_index(argc > write ? args[write] : ETAG_UNDEFINED, &idx)) return 0;
    const uint8_t *ta = cage + (uint32_t)receiver;
    /* Exactly a fixed-length Uint8Array. */
    if ((rd_u32(ta) & (0xffff00ffu | FLAG_TA_AUTO_LEN)) != CELL_TYPED_ARRAY ||
        (uint64_t)idx + width > rd_u32(ta + 4)) return 0;
    if (!write) {
        const uint8_t *data;
        if (!ept_resolve_typed_array_ro(vm, ta, &data, &cap) || (uint64_t)idx + width > cap) return 0;
        *out = f64_to_u64(dataview_number(data + idx, k, (aux >> 3) & 1u));
        return 1;
    }
    uint8_t *data;
    if (!argc || args[0] >= FIRST_TAG_BITS || !ept_resolve_typed_array_rw(vm, ta, &data, &cap) ||
        (uint64_t)idx + width > cap) return 0;
    double value = u64_to_f64(args[0]);
    if (k < 6u && !(value >= low[k] && value <= high[k])) return 0;
    dataview_store_number(data + idx, k, (aux >> 3) & 1u, value);
    *out = f64_to_u64((double)(idx + width));
    return 1;
}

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
/* Read what a leaf's only purpose is to return: its first captured variable.
 * A call also declines `undefined`, so a function that remembers its answer can compute it.
 * @ref LLP 0019.003#3-built-in-identity-and-discovery — a Node global costs what a data property does. */
IBEX_ALWAYS_INLINE int host_leaf_captured(const uint8_t *cage, uint64_t getter, uint64_t *value) {
    const uint8_t *fn = cage + (uint32_t)getter;
    uint64_t header;
    memcpy(&header, fn, 8);
    if ((uint8_t)header != CELL_NATIVE_FN || header >> 32 != BID_HOST_LEAF ||
        (uint16_t)(header >> 16) != HOST_LEAF_CAPTURED) return 0;
    uint32_t closure = rd_u32(fn + OFF_NF_BOUND_CAP);
    return rd_u16(cage + closure + 2) != 0u && captured_cell(cage, PTAG_OBJECT | closure, 0, value);
}

#endif
