/* @ref LLP 0037.000#113 — the interpreter and inlined region guard the same method. */
#include "dispatch_map_lookup.h"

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
