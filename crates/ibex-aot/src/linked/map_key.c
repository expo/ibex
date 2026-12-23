/* @ref LLP 0037.000#185 — all callers of these probes have already
 * checked the live receiver and unbound Map.get or Map.has method.
 * Only integer arithmetic survives between probes. */
typedef struct {
    uint32_t packed, ordinal, hash, hint;
} Ib4MapKey;

/* @ref LLP 0032.004#2.2 — the iterator has already published its
 * key. Read a possible position without changing the iterator. */
IBEX_ALWAYS_INLINE uint32_t ib4_map_hint(const VmState *vm,const uint8_t *c,uint64_t it) {
    if ((it&PTAG_MASK)!=PTAG_OBJECT || !vm->iter_obj_shape) return 0;
    const uint8_t *o=c+(uint32_t)it;
    if (*o!=CELL_OBJECT || (rd_u32(o)>>16)<4 || rd_u32(o+4)!=vm->iter_obj_shape ||
        rd_u32(o+OFF_OBJ_SLOTS+8)!=((4u<<3)|STAG_SMI)) return 0;
    uint32_t next=rd_u32(o+OFF_OBJ_SLOTS+4);
    if ((next&STAG_MASK)!=STAG_SMI || (int32_t)next<8) return 0;
    return ((next>>3)-1u)<<1;
}

IBEX_ALWAYS_INLINE Ib4MapKey ib4_map_key(const VmState *vm,const uint8_t *c,
                                        uint64_t key,uint64_t it) {
    if (key>=f64_to_u64(268435456.0)) return (Ib4MapKey){0};
    double d=u64_to_f64(key);
    uint32_t n=(uint32_t)d;
    if ((double)n!=d) return (Ib4MapKey){0};
    /* @ref LLP 0037.000#239 — match coll_probe_number. The unsigned
     * bound excludes negative zero and all NaNs before hashing. */
    uint32_t h=(uint32_t)(key^(key>>32));
    h^=h>>16; h*=0x7feb352du; h^=h>>15; h*=0x846ca68bu; h^=h>>16;
    return (Ib4MapKey){(n<<3)|STAG_SMI,n<<1,h,ib4_map_hint(vm,c,it)};
}

IBEX_ALWAYS_INLINE int ib4_map_probe(const VmState *vm,const uint8_t *c,
        uint64_t map,Ib4MapKey k,uint32_t bid,uint64_t *value) {
    const uint8_t *m=c+(uint32_t)map;
    if ((rd_u32(m)&0xffff00ffu)!=CELL_MAP) return 0;
    uint32_t epoch=rd_u32(m+OFF_COLL_PAD), entries=rd_u32(m+OFF_COLL_ENTRIES);
    if ((epoch && epoch!=vm->obj_hash_epoch) || !entries) return 0;
    const uint8_t *list=c+entries, *slots=list+OFF_SVA_SLOTS;
    uint32_t len=rd_u32(list+OFF_SVA_LEN);
    if (len>rd_u32(list+OFF_HDR_EXTRA) || len<2u) return 0;
    uint32_t at=k.ordinal;
    if (at+1u<len && rd_u32(slots+at*4u)==k.packed) goto match;
    at=k.hint;
    if (at+1u<len && rd_u32(slots+at*4u)==k.packed) goto match;
    /* A different key may be boxed even when this search key fits
     * in a word. A collision without a proven result stays generic. */
    uint32_t table=rd_u32(m+OFF_COLL_HT);
    if (table) {
        const uint8_t *ht=c+table;
        uint32_t n=rd_u32(ht+OFF_SVA_LEN);
        if (!n || (n&(n-1u)) || n>rd_u32(ht+OFF_HDR_EXTRA)) return 0;
        uint32_t b=rd_u32(ht+OFF_SVA_SLOTS+(size_t)(k.hash&(n-1u))*4u);
        if (b==SV_EMPTY) {
            *value=bid==BID_MAP_GET?ETAG_UNDEFINED:ETAG_FALSE;
            return 1;
        }
        if (b==0xfffffffcu) return 0; /* tombstone */
        at=b>>3;
        if (!(at&1u) && at+1u<len && rd_u32(slots+at*4u)==k.packed) goto match;
    }
    return 0;
match:
    *value=bid==BID_MAP_GET?unpack_sv(c,rd_u32(slots+at*4u+4u)):ETAG_TRUE;
    return 1;
}

IBEX_ALWAYS_INLINE int ib4_map_read(VmState *vm,uint8_t *c,uint64_t map,uint64_t key,
                                     uint32_t bid,Ib4MapKey k,uint64_t *result) {
    if (!k.packed) return try_resolved_map_lookup(vm,c,map,key,bid,result);
    if (!ib4_map_probe(vm,c,map,k,bid,result))
        return ibex_try_coll_lookup_fast(vm,c,map,&key,(bid<<16)|1u,result);
#ifdef IB4_KEY_AUDIT
    uint64_t actual;
    if (!ibex_try_coll_lookup_fast(vm,c,map,&key,(bid<<16)|1u,&actual) ||
            actual!=*result) __builtin_trap();
#endif
    return 1;
}
