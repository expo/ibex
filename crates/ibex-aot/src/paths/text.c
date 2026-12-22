#ifndef IB4_DIRECT_TEXT
#define IB4_DIRECT_TEXT
/* @ref LLP 0037.000#181 — only primitive operands with an already resolved, unbound method.
 * All pointer arithmetic is confined to the validated one-byte views. */
IBEX_ALWAYS_INLINE int ib4_latin1(VmState *vm, const uint8_t *c, uint64_t value,
                                const uint8_t **data, uint32_t *units) {
    if ((value & PTAG_MASK)!=PTAG_STRING) return 0;
    const uint8_t *s=c+(uint32_t)value;
    uint32_t h=rd_u32(s), bytes;
    return !(h&FLAG_TWO_BYTE) && str_raw_view(vm,c,s,h,data,units,&bytes);
}

IBEX_ALWAYS_INLINE int ib4_resolved_text(VmState *vm, uint8_t *c, uint64_t fn,
        uint64_t tv, unsigned id, uint64_t x, uint64_t y, uint64_t *out) {
    if (!ib4_native_id(c,fn,id)) return 0;
    if (id==BID_STRING_CTOR) {
        if ((x&PTAG_MASK)!=PTAG_STRING) return 0;
        *out=x;
        return 1;
    }
    /* All boxed operands have NaN encodings and fail the ordered
     * range tests before any floating-to-integer conversion. */
    if (id==BID_STRING_FROM_CHAR_CODE) {
        double d=u64_to_f64(x);
        if (!(d>=0.0 && d<128.0) || !vm->ascii_chars[(uint32_t)d]) return 0;
        *out=PTAG_STRING|vm->ascii_chars[(uint32_t)d];
        return 1;
    }
    const uint8_t *s,*q;
    uint32_t len,size;
    if (!ib4_latin1(vm,c,tv,&s,&len)) return 0;
    if (id==BID_STRING_SLICE || id==BID_STRING_SUBSTRING) {
        double begin=u64_to_f64(x), end=y==ETAG_UNDEFINED ? (double)len : u64_to_f64(y);
        if (!(begin>=0 && begin<=end && end<=(double)len) || vm->gc_stress) return 0;
        uint32_t lo=(uint32_t)begin, count=(uint32_t)end-lo;
        if (count==len) { *out=tv; return 1; }
        if (!count) {
            if (!vm->empty_str) return 0;
            *out=PTAG_STRING|vm->empty_str;
            return 1;
        }
        if (count==1 && s[lo]<128 && vm->ascii_chars[s[lo]]) {
            *out=PTAG_STRING|vm->ascii_chars[s[lo]];
            return 1;
        }
        /* Match the VM's short inline string. Decline before bumping
         * the nursery on a large slice or a pending collection. */
        if (count>64) return 0;
        uint32_t bytes=(16u+count+7u)&~7u, off=vm->nursery_ptr;
        if ((uint64_t)off+bytes>vm->nursery_end) return 0;
        uint64_t header=(uint64_t)count<<32, kind=header|CELL_STRING_INLINE;
        uint8_t *dst=c+off;
        vm->nursery_ptr=off+bytes;
        memcpy(dst,&kind,8);
        memcpy(dst+8,&header,8);
        memcpy(dst+16,s+lo,count);
        *out=PTAG_STRING|off;
        return 1;
    }
    if (!ib4_latin1(vm,c,x,&q,&size) || size>4096) return 0;
    uint32_t from=id==BID_STRING_ENDS_WITH?len:0;
    if (y!=ETAG_UNDEFINED) {
        double d=u64_to_f64(y);
        if (!(d>=0 && d<=(double)len)) return 0;
        from=(uint32_t)d;
    }
    if (id==BID_STRING_ENDS_WITH || id==BID_STRING_STARTS_WITH) {
        int fits=id==BID_STRING_ENDS_WITH ? size<=from : size<=len-from;
        int match=fits && (!size || !memcmp(s+(id==BID_STRING_ENDS_WITH?from-size:from),q,size));
        *out=ETAG_BOOL|(unsigned)match;
        return 1;
    }
    if (len>4096) return 0;
    int32_t found=-1;
    if (!size) found=(int32_t)from;
    else if (size<=len-from) {
        const uint8_t *cur=s+from, *end=s+(len-size)+1;
        while (cur<end) {
            cur=memchr(cur,*q,(size_t)(end-cur));
            if (!cur) break;
            if (size==1 || !memcmp(cur+1,q+1,size-1)) { found=(int32_t)(cur-s); break; }
            ++cur;
        }
    }
    *out=id==BID_STRING_INCLUDES ? ETAG_BOOL|(uint64_t)(found>=0) : f64_to_u64((double)found);
    return 1;
}
#endif
