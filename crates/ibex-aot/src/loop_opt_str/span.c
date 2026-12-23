#ifndef IBEX_TEXT_SPANS
#define IBEX_TEXT_SPANS
#define IB4_TEXT_STOP UINT32_C(0x80000000)
/* @ref LLP 0037.000#243 — indexes and lengths count UTF-16 code units.
 * An input can be a slice. Copy wide units without assuming alignment. */
IBEX_ALWAYS_INLINE uint16_t ib4_span_unit(const uint8_t *s) {
    uint16_t u;
    memcpy(&u,s,2);
    return u;
}

IBEX_ALWAYS_INLINE void ib4_span_copy(uint8_t *dst, unsigned wide,
        const uint8_t *src, unsigned from, uint32_t n) {
    if (wide == from) {
        if (n) memcpy(dst,src,n<<wide);
    } else if (wide) {
        for (uint32_t j=0;j<n;++j) {
            uint16_t u=src[j];
            memcpy(dst+2u*j,&u,2);
        }
    } else {
        /* The scan proved that each appended unit fits in one byte. */
        for (uint32_t j=0;j<n;++j) dst[j]=(uint8_t)ib4_span_unit(src+2u*j);
    }
}

/* No view outlives this call. The nursery reservation cannot collect. */
static __attribute__((noinline,unused)) uint32_t ib4_span(
        VmState *vm, uint8_t *c, uint64_t text, uint64_t start, uint64_t limit,
        uint64_t prefix, unsigned stop, uint32_t budget, uint64_t *out) {
    if (budget<3 || vm->gc_stress || (text&PTAG_MASK)!=PTAG_STRING ||
        (prefix&PTAG_MASK)!=PTAG_STRING) return 0;
    const uint8_t *s=c+(uint32_t)text,*p=c+(uint32_t)prefix,*src,*acc;
    uint32_t sh=rd_u32(s),ph=rd_u32(p),len,bytes,used,size;
    if (!str_raw_view(vm,c,s,sh,&src,&len,&bytes) ||
        !str_raw_view(vm,c,p,ph,&acc,&used,&size) || used>=4096u) return 0;
    double i=u64_to_f64(start),end=u64_to_f64(limit);
    if (!(i>=0.0 && i<end && end<=len && (uint32_t)i==i && (uint32_t)end==end)) return 0;
    uint32_t n=(uint32_t)end-(uint32_t)i;
    if (n>=budget) n=budget-1u;
    if (n>4096u-used) n=4096u-used;
    unsigned input=!!(sh&FLAG_TWO_BYTE),initial=!!(ph&FLAG_TWO_BYTE),wide=initial;
    src+=(size_t)(uint32_t)i<<input;
    uint32_t possible=n;
    if (input) {
        for (uint32_t j=0;j<n;++j) {
            uint16_t u=ib4_span_unit(src+2u*j);
            if (u==stop) { n=j; break; }
            wide|=u>255u;
        }
    } else {
        const uint8_t *cut=memchr(src,stop,n);
        if (cut) n=(uint32_t)(cut-src);
    }
    uint32_t hit=n<possible?IB4_TEXT_STOP:0;
    if (!n) return hit;
    if (n<2u && !hit) return 0;
    uint32_t total=used+n,off=vm->nursery_ptr,cell=(OFF_STR_INLINE_DATA+(total<<wide)+7u)&~7u;
    if (off>vm->nursery_end || cell>vm->nursery_end-off) return 0;
    uint8_t *dst=c+off;
    uint32_t header[4]={CELL_STRING_INLINE|(wide?FLAG_TWO_BYTE:0u),total,0,total<<wide};
    memcpy(dst,header,sizeof(header));
    ib4_span_copy(dst+OFF_STR_INLINE_DATA,wide,acc,initial,used);
    ib4_span_copy(dst+OFF_STR_INLINE_DATA+(used<<wide),wide,src,input,n);
    vm->nursery_ptr=off+cell;
    *out=PTAG_STRING|off;
    return n|hit;
}
#endif
