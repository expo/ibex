#ifndef IBEX_AOT_PATH_VALUES
#define IBEX_AOT_PATH_VALUES
typedef struct {
    uint32_t storage, offset;
} Ib4Slot;
/* @ref LLP 0037.000#132 — representation checks are local to the
 * operation. A small integer never aliases the boxed representation
 * of negative zero. All other payloads use normal recovery. */
IBEX_ALWAYS_INLINE int ib4_inline(const uint8_t *c, uint64_t v, const Pic4 *pic,
                                 int write, Ib4Slot *place) {
    if ((v&PTAG_MASK)!=PTAG_OBJECT) return 0;
    uint32_t obj=(uint32_t)v;
    uint64_t h;
    memcpy(&h,c+obj,8);
    const PicEntry *p=pic->entries;
    uint32_t flags=write ? FLAG_FROZEN|FLAG_IMMUTABLE_PROTO|FLAG_NON_EXTENSIBLE : 0;
    if (((uint32_t)h & (255u|flags))!=CELL_OBJECT || !p->shape_id ||
        p->shape_id!=(uint32_t)(h>>32) || (uint8_t)p->kind_epoch!=PIC_OWN_INLINE ||
        p->slot>=((uint32_t)h>>16)) return 0;
    *place=(Ib4Slot){obj,OFF_OBJ_SLOTS+4u*p->slot};
    return 1;
}

IBEX_ALWAYS_INLINE int ib4_unpack(const uint8_t *c, const uint8_t *address,
                                 unsigned kind, int verify, uint64_t *out) {
    uint32_t v=rd_u32(address);
    uint32_t tag=v&STAG_MASK;
    uint64_t x;
    switch(kind) {
    case 1:
        if(tag!=STAG_SMI) return 0;
        x=f64_to_u64((double)((int32_t)v>>3)); break;
    case 4:
        if(tag!=STAG_STRING) return 0;
        x=PTAG_STRING|(v&~STAG_MASK); break;
    case 8:
        if(v!=SV_TRUE && v!=SV_FALSE) return 0;
        x=v==SV_TRUE ? ETAG_TRUE : ETAG_FALSE; break;
    case 16:
        if(tag!=STAG_OBJECT || !v) return 0;
        x=PTAG_OBJECT|v; break;
    case 256:
        if(tag!=STAG_CELL) return 0;
        x=PTAG_CELL|(v&~STAG_MASK); break;
    case 1024:
        if(v!=SV_UNDEFINED) return 0;
        x=ETAG_UNDEFINED; break;
    case 2048:
        if(v!=SV_NULL) return 0;
        x=ETAG_NULL; break;
    default: return 0;
    }
    if (verify && unpack_sv(c,v)!=x) __builtin_trap();
    *out=x;
    return 1;
}

IBEX_ALWAYS_INLINE int ib4_pack(VmState *vm, uint8_t *c, Ib4Slot place,
                               uint64_t v, unsigned kind, int verify) {
    uint32_t sv;
    switch (kind) {
    case 1: {
        double d=u64_to_f64(v);
        if (!(d>=-268435456.0 && d<=268435455.0)) return 0;
        int32_t i=(int32_t)d;
        if (f64_to_u64((double)i)!=v) return 0;
        sv=((uint32_t)i<<3)|STAG_SMI;
        break;
    }
    case 4:
        if ((v&(PTAG_MASK|7u))!=PTAG_STRING) return 0;
        sv=(uint32_t)v|STAG_STRING; break;
    case 8:
        if(v!=ETAG_FALSE && v!=ETAG_TRUE) return 0;
        sv=v==ETAG_TRUE ? SV_TRUE : SV_FALSE; break;
    case 16:
        if ((v&(PTAG_MASK|7u))!=PTAG_OBJECT) return 0;
        sv=(uint32_t)v; break;
    case 1024:
        if(v!=ETAG_UNDEFINED) return 0;
        sv=SV_UNDEFINED; break;
    case 2048:
        if(v!=ETAG_NULL) return 0;
        sv=SV_NULL; break;
    default: return 0;
    }
    if(verify && unpack_sv(c,sv)!=v) __builtin_trap();
    memcpy(c+place.storage+place.offset,&sv,4);
    if (kind==4 || kind==16) check_write_barrier(vm,c,place.storage,sv);
    return 1;
}
IBEX_ALWAYS_INLINE int ib4_object_element(const uint8_t *c,uint64_t v,int32_t key,uint64_t *out) {
    if ((v&PTAG_MASK)!=PTAG_OBJECT || key<0) return 0;
    const uint8_t *o=c+(uint32_t)v;
    uint32_t m=rd_u32(o),i=(uint32_t)key;
    if ((m&(255u|FLAG_ARRAY_HAS_INDEX_PROPS))!=CELL_ARRAY ||
        (m>>16)!=1u || i>=rd_u32(o+OFF_HDR_EXTRA)) return 0;
    uint32_t s=rd_u32(o+OFF_ARR_STORAGE);
    if(!s || i>=rd_u32(c+s+OFF_SVA_LEN)) return 0;
    uint32_t raw=rd_u32(c+s+OFF_SVA_SLOTS+4u*(size_t)i);
    if(!raw || raw==SV_EMPTY || (raw&STAG_MASK)!=STAG_OBJECT) return 0;
    *out=PTAG_OBJECT|raw;
    return 1;
}
/* @ref LLP 0037.000.000#3 — one live array per effect interval.
 * A successful dynamic write through this owner or a possible push
 * ends the interval. Object fields use independent, checked layouts. */
typedef struct {
    uint64_t owner;
    const uint8_t *slots;
    uint32_t length;
} Ib4Dense;
static __attribute__((noinline,unused)) int
ib4_bind_dense(const uint8_t *c,uint64_t v,Ib4Dense *entry) {
    if ((v&PTAG_MASK)!=PTAG_OBJECT) return 0;
    const uint8_t *o=c+(uint32_t)v;
    uint32_t m=rd_u32(o),length=rd_u32(o+OFF_HDR_EXTRA);
    if ((m&(255u|FLAG_ARRAY_HAS_INDEX_PROPS))!=CELL_ARRAY || (m>>16)!=1u) return 0;
    uint32_t s=rd_u32(o+OFF_ARR_STORAGE);
    if (!s) return 0;
    uint32_t size=rd_u32(c+s+OFF_SVA_LEN);
    *entry=(Ib4Dense){v,c+s+OFF_SVA_SLOTS,length<size?length:size};
    return 1;
}
IBEX_ALWAYS_INLINE int ib4_dense(const uint8_t *c,Ib4Dense *entry,
                                uint64_t v,int32_t key,uint64_t *out) {
    if (entry->owner!=v && !ib4_bind_dense(c,v,entry)) return 0;
    if (key<0 || (uint32_t)key>=entry->length) return 0;
    uint32_t raw=rd_u32(entry->slots+4u*(size_t)key);
    if (!raw || raw==SV_EMPTY || (raw&STAG_MASK)!=STAG_OBJECT) return 0;
    *out=PTAG_OBJECT|raw;
    return 1;
}
#endif
