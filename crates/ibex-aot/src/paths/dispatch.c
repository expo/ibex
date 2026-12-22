/* @ref LLP 0037.000#197 — the router and the called helper have
 * the same success/failure contract. Never try both for one probe. */
extern int ibex_try_has_own_fast(VmState *, uint8_t *, uint64_t, const uint64_t *, uint32_t, uint64_t *);
extern int ibex_try_str_starts_ends_with_fast(VmState *, uint8_t *, uint64_t, const uint64_t *, uint32_t, uint64_t *);
extern int ibex_try_object_assign_fast(VmState *, uint8_t *, const uint64_t *, uint32_t, uint64_t *);
extern int ibex_try_array_push_fast(VmState *, uint8_t *, uint64_t, const uint64_t *, uint32_t, uint64_t *);
IBEX_ALWAYS_INLINE int ib4_route(VmState *vm, uint8_t *c, uint64_t cv, uint64_t tv,
                                uint32_t id, const uint64_t *a, uint32_t n, uint64_t *ret) {
    const uint8_t *p=c+(uint32_t)cv;
    if ((rd_u32(p)&(255u|FLAG_NF_BOUND_PTR))!=CELL_NATIVE_FN ||
        rd_u32(p+OFF_HDR_EXTRA)!=id || rd_u32(p+OFF_NF_BOUND_CAP)) return 0;
    switch (id) {
    case BID_OBJECT_KEYS:
        return n && ibex_try_call_builtin_extra(vm,c,id,a,n,ret);
    case BID_OBJECT_ASSIGN:
        return ibex_try_object_assign_fast(vm,c,a,n,ret);
    case BID_OBJECT_HAS_OWN: case BID_OBJECT_PROTO_HAS_OWN:
        return ibex_try_has_own_fast(vm,c,tv,a,(id<<16)|n,ret);
    case BID_ARRAY_PUSH:
        return ibex_try_array_push_fast(vm,c,tv,a,n,ret);
    case BID_ARRAY_SLICE:
        return ibex_try_array_slice_fast(vm,c,tv,a,n,ret);
    case BID_MAP_GET: case BID_MAP_HAS: case BID_SET_HAS:
        return ibex_try_coll_lookup_fast(vm,c,tv,a,(id<<16)|n,ret);
    case BID_MAP_SET: case BID_MAP_DELETE: case BID_SET_ADD: case BID_SET_DELETE: case BID_ITERATOR_NEXT:
        return ibex_try_call_coll_fast(vm,c,id,tv,a,n,ret);
    case BID_MAP_KEYS: case BID_MAP_VALUES: case BID_MAP_ENTRIES: case BID_SET_VALUES: case BID_ARRAY_VALUES:
        return ibex_try_coll_iter_create_fast(vm,c,id,tv,ret);
    case BID_STRING_STARTS_WITH: case BID_STRING_ENDS_WITH:
        return ibex_try_str_starts_ends_with_fast(vm,c,tv,a,(id<<16)|n,ret);
    case BID_STRING_FROM_CHAR_CODE: case BID_REFLECT_GET:
    case BID_WEAKMAP_GET: case BID_WEAKMAP_SET: case BID_WEAKMAP_HAS:
        return ibex_try_call_extra_fast(vm,c,id,tv,a,n,ret);
    case BID_MATH_CLZ32: {
        if (!n || a[0]>=FIRST_TAG_BITS) return 0;
        uint32_t u=(uint32_t)js_to_i32(u64_to_f64(a[0]));
        *ret=f64_to_u64((double)(u ? (uint32_t)__builtin_clz(u) : 32u));
        return 1;
    }
    case BID_MATH_ROUND: {
        if (!n || a[0]>=FIRST_TAG_BITS) return 0;
        double x=u64_to_f64(a[0]);
        if (isfinite(x) && x!=0 && fabs(x)<4503599627370496.0) {
            double f=floor(x);
            x=x>=-0.5 && x<0 ? -0.0 : (x-f>=0.5 ? f+1.0 : f);
        }
        *ret=f64_to_u64(x);
        return 1;
    }
    default: return 0;
    }
}
