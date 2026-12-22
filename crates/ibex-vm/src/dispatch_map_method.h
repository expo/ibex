/* @ref LLP 0037.000#113 — the interpreter and inlined region guard the same method. */
#include "dispatch_map_lookup.h"

/* @ref LLP 0032.003#2.3 — the cache identifies a slot. Reload its current
 * function before bypassing the ordinary property call. */
IBEX_ALWAYS_INLINE uint32_t cached_collection_method(
    const VmState *vm, const uint8_t *cage, const PicEntry *first, uint64_t receiver,
    uint32_t kind, uint32_t shape, uint32_t prototype
) {
    if (__builtin_expect((receiver & PTAG_MASK) != PTAG_OBJECT, 0)) return 0;
    const uint8_t *collection = cage + (uint32_t)receiver;
    if (__builtin_expect(*collection != kind, 1)) return 0;
    if (first->shape_id != shape ||
        first->kind_epoch != ((vm->proto_epoch << 8) | PIC_PROTO_INLINE)) return 0;
    uint32_t proto, props, slot;
    memcpy(&proto, collection + OFF_COLL_PROTO, 4);
    memcpy(&props, collection + OFF_COLL_PROPS, 4);
    if (props || !proto || proto != prototype || proto != first->aux_u32) return 0;
    if (cage[proto] != CELL_OBJECT || first->slot >= (rd_u32(cage + proto) >> 16)) return 0;
    memcpy(&slot, cage + proto + OFF_OBJ_SLOTS + first->slot * 4u, 4);
    if (!slot || (slot & STAG_MASK) != STAG_OBJECT) return 0;
    uint64_t header;
    memcpy(&header, cage + slot, 8);
    if ((uint8_t)header != CELL_NATIVE_FN || (header & FLAG_NF_BOUND_PTR) ||
        rd_u32(cage + slot + OFF_NF_BOUND_CAP) || !vm->proto_epoch) return 0;
    return header >> 32;
}

IBEX_ALWAYS_INLINE uint32_t cached_map_method(
    const VmState *vm, const uint8_t *cage, const PicEntry *first, uint64_t receiver
) {
    return cached_collection_method(vm, cage, first, receiver, CELL_MAP, SYNTH_SHAPE_MAP, vm->map_proto);
}

const uint8_t *ibex_open_map_keys(
    VmState *vm, uint8_t *cage, const Pic4 *ics, uint64_t *regs, const uint8_t *ip, uint64_t map
);

/* @ref LLP 0037.000#185 — the caller has already proved the current
 * Map receiver and the identity of an unbound get or has method. */
IBEX_ALWAYS_INLINE int try_resolved_map_lookup(
    VmState *vm, uint8_t *cage, uint64_t receiver, uint64_t key, uint32_t bid, uint64_t *result
) {
    if (try_map_key(vm, cage, receiver, key, bid, result)) return 1;
    return ibex_try_coll_lookup_fast(vm, cage, receiver, &key, (bid << 16) | 1u, result);
}

IBEX_ALWAYS_INLINE int try_cached_map_lookup(
    VmState *vm, uint8_t *cage, const PicEntry *first, uint64_t receiver,
    uint64_t key, uint64_t *result
) {
    uint32_t bid = cached_map_method(vm, cage, first, receiver);
    if (bid != BID_MAP_GET && bid != BID_MAP_HAS) return 0;
    return try_resolved_map_lookup(vm, cage, receiver, key, bid, result);
}
