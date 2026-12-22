#ifndef IBEX_ARRAY_CHANGE
#define IBEX_ARRAY_CHANGE
/* @ref LLP 0037.000.000#4 — commit a single call, after checking
 * every byte needed for a dense array operation. The caller already
 * holds the actual arguments, including any evaluated method. */
IBEX_ALWAYS_INLINE int ib4_array_change(VmState *vm,uint8_t *c,uint64_t fn,
        uint64_t recv,unsigned bid,uint64_t arg,uint64_t *out) {
    if ((recv&PTAG_MASK)!=PTAG_OBJECT || (fn&PTAG_MASK)!=PTAG_OBJECT) return 0;
    const uint8_t *p=c+(uint32_t)fn;
    if ((rd_u32(p)&(255u|FLAG_NF_BOUND_PTR))!=CELL_NATIVE_FN ||
        rd_u32(p+OFF_HDR_EXTRA)!=bid || rd_u32(p+OFF_NF_BOUND_CAP)) return 0;
    uint8_t *a=c+(uint32_t)recv;
    uint32_t meta=rd_u32(a);
    if ((meta&(255u|FLAG_ARRAY_HAS_INDEX_PROPS|FLAG_FROZEN))!=CELL_ARRAY ||
        meta>>16!=1u || rd_u32(a+OFF_ARR_PROTO)!=vm->array_proto) return 0;
    uint32_t st=rd_u32(a+OFF_ARR_STORAGE), n=rd_u32(a+OFF_HDR_EXTRA);
    if (!st) return 0;
    uint8_t *s=c+st;
    if (*s!=CELL_SV_ARRAY || rd_u32(s+OFF_SVA_LEN)!=n) return 0;
    uint32_t cap=rd_u32(s+OFF_HDR_EXTRA), word;
    if (bid==BID_ARRAY_PUSH) {
        if (vm->array_push_clean_epoch!=vm->proto_epoch || n>=cap ||
            !pack_sv_noalloc(arg,&word) || word==SV_EMPTY) return 0;
        memcpy(s+OFF_SVA_SLOTS+4u*(size_t)n,&word,4);
        check_write_barrier(vm,c,st,word);
        ++n;
        *out=f64_to_u64((double)n);
    } else {
        if (n>cap || !n) return 0;
        --n;
        uint8_t *last=s+OFF_SVA_SLOTS+4u*(size_t)n;
        word=rd_u32(last);
        if (word==SV_EMPTY) return 0;
        *out=unpack_sv(c,word);
        uint32_t empty=SV_EMPTY;
        memcpy(last,&empty,4);
    }
    memcpy(s+OFF_SVA_LEN,&n,4);
    memcpy(a+OFF_HDR_EXTRA,&n,4);
    return 1;
}
#endif
