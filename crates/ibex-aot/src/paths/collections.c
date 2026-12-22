#ifndef IB4_COLLECTION_LOOKUP
#define IB4_COLLECTION_LOOKUP
/* @ref LLP 0037.000#113 — a receiver can have own properties or a new
 * prototype. Check that the observed method still names a pure lookup. */
IBEX_ALWAYS_INLINE int ib4_lookup(VmState *vm, uint8_t *c, const PicEntry *first,
                                 uint64_t obj, uint64_t key, uint64_t *out) {
    if (first->shape_id==SYNTH_SHAPE_SET) {
        if (cached_collection_method(vm,c,first,obj,CELL_SET,SYNTH_SHAPE_SET,vm->set_proto)
                != BID_SET_HAS) return 0;
        return ibex_try_coll_lookup_fast(vm,c,obj,&key,(BID_SET_HAS<<16)|1u,out);
    }
    if (first->shape_id==SYNTH_SHAPE_WEAKMAP) {
        uint32_t bid=cached_collection_method(vm,c,first,obj,CELL_WEAKMAP,
                                              SYNTH_SHAPE_WEAKMAP,vm->weakmap_proto);
        if (bid!=BID_WEAKMAP_GET && bid!=BID_WEAKMAP_HAS) return 0;
        return ibex_try_call_native_fast(vm,c,bid,obj,&key,1u,out);
    }
    return try_cached_map_lookup(vm,c,first,obj,key,out);
}
#endif
