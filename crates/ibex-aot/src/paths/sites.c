#ifndef IBEX_AOT_VALUE_SITES
#define IBEX_AOT_VALUE_SITES
/* @ref LLP 0037.000#132 — pure fast operations only. Read the actual
 * callee after argument evaluation. Decline before any coercion. */
IBEX_ALWAYS_INLINE int ib4_native_id(const uint8_t *c,uint64_t fn,unsigned bid) {
    if ((fn & PTAG_MASK)!=PTAG_OBJECT || !(uint32_t)fn) return 0;
    const uint8_t *p=c+(uint32_t)fn;
    if ((rd_u32(p)&(255u|FLAG_NF_BOUND_PTR))!=CELL_NATIVE_FN ||
        rd_u32(p+OFF_HDR_EXTRA)!=bid || rd_u32(p+OFF_NF_BOUND_CAP)) return 0;
    return 1;
}
IBEX_ALWAYS_INLINE int ib4_builtin(VmState *vm, uint8_t *c, uint64_t fn, uint64_t tv,
                                   unsigned bid, const uint64_t *a, unsigned n, uint64_t *res) {
    if (!ib4_native_id(c,fn,bid)) return 0;
    if (bid==BID_ARRAY_IS_ARRAY) return inline_try_array_is_array(vm,c,a[0],res);
    if (bid==BID_SET_HAS || bid==BID_MAP_HAS || bid==BID_MAP_GET) {
        if ((a[0]&PTAG_MASK)!=PTAG_STRING) return 0;
        return ibex_try_coll_lookup_fast(vm,c,tv,a,(bid<<16)|1u,res);
    }
    if (bid>=BID_DATAVIEW_GET_INT8 && bid<=BID_DATAVIEW_GET_FLOAT64)
        return ibex_try_call_dataview_fast(vm,c,bid,tv,a,n,res);
    if (bid==BID_NUMBER_IS_SAFE_INTEGER || bid==BID_NUMBER_IS_INTEGER ||
        bid==BID_NUMBER_IS_NAN || bid==BID_NUMBER_IS_FINITE) {
        int ok=0;
        if (a[0]<FIRST_TAG_BITS) {
            double x=u64_to_f64(a[0]);
            if (bid==BID_NUMBER_IS_NAN) ok=x!=x;
            else if (bid==BID_NUMBER_IS_FINITE) ok=isfinite(x);
            else ok=isfinite(x) && trunc(x)==x &&
                (bid!=BID_NUMBER_IS_SAFE_INTEGER || fabs(x)<=9007199254740991.0);
        }
        *res=ok?ETAG_TRUE:ETAG_FALSE;
        return 1;
    }
    if (a[0]>=FIRST_TAG_BITS) return 0;
    double x=u64_to_f64(a[0]);
    if (bid==BID_STRING_CHAR_CODE_AT || bid==BID_STRING_CHAR_AT) {
        if ((tv&PTAG_MASK)!=PTAG_STRING) return 0;
        const uint8_t *s=c+(uint32_t)tv, *bytes;
        uint32_t meta=rd_u32(s), length, count;
        if (!str_raw_view(vm,c,s,meta,&bytes,&length,&count) ||
            !(x>=0 && x<(double)length)) return 0;
        uint32_t i=(uint32_t)x;
        uint16_t ch;
        if (meta&FLAG_TWO_BYTE) memcpy(&ch,bytes+2u*(size_t)i,2);
        else ch=bytes[i];
        if (bid==BID_STRING_CHAR_AT) {
            if (ch>=128u || !vm->ascii_chars[ch]) return 0;
            *res=PTAG_STRING|vm->ascii_chars[ch];
        } else *res=f64_to_u64((double)ch);
        return 1;
    }
    if (bid==BID_MATH_MIN || bid==BID_MATH_MAX) {
        uint64_t acc=a[0];
        if (x!=x) return 0;
        for(unsigned i=1;i<n;i++) {
            if (a[i]>=FIRST_TAG_BITS) return 0;
            double y=u64_to_f64(a[i]);
            if (y!=y) return 0;
            if (y==x) acc=bid==BID_MATH_MIN ? (acc|a[i]) : (acc&a[i]);
            else if (bid==BID_MATH_MIN ? y<x : y>x) acc=a[i];
            x=u64_to_f64(acc);
        }
        *res=acc;
        return 1;
    }
    switch(bid) {
    case BID_MATH_ABS: x=fabs(x); break;
    case BID_MATH_FLOOR: x=floor(x); break;
    case BID_MATH_CEIL: x=ceil(x); break;
    case BID_MATH_TRUNC: x=trunc(x); break;
    case BID_MATH_SQRT: x=sqrt(x); break;
    case BID_MATH_POW:
        if (a[1]!=f64_to_u64(2.0)) return 0;
        x=x*x;
        break;
    default: return 0;
    }
    *res=f64_to_u64(x);
    return 1;
}
#endif
