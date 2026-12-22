#ifndef IBEX_AOT_VALUE_SLOTS
#define IBEX_AOT_VALUE_SLOTS
/* @ref LLP 0037.000#133 — keep the ordinary bytecode operation as the
 * fallback. The first cache entry and observed tag are predictions. */
IBEX_ALWAYS_INLINE int ib4_own_slot(const uint8_t *c, uint64_t obj, const Pic4 *pic,
                                    int overflow, int write, Ib4Slot *place) {
    if ((obj&PTAG_MASK)!=PTAG_OBJECT) return 0;
    const uint8_t *o=c+(uint32_t)obj;
    const PicEntry *p=pic->entries;
    uint64_t h;
    memcpy(&h,o,8);
    if (write && ((uint32_t)h & (FLAG_FROZEN|FLAG_IMMUTABLE_PROTO|FLAG_NON_EXTENSIBLE)))
        return 0;
    if (!overflow) {
        uint64_t key;
        memcpy(&key,p,8);
        if ((uint8_t)h!=CELL_OBJECT || PIC_OWN_KEY(h)!=key || !p->shape_id ||
            p->slot>=((uint32_t)h>>16)) return 0;
        *place=(Ib4Slot){(uint32_t)obj,OFF_OBJ_SLOTS+4u*p->slot};
        return 1;
    }
    if ((uint8_t)h!=CELL_OBJECT || !p->shape_id || p->shape_id!=(uint32_t)(h>>32) ||
        (uint8_t)p->kind_epoch!=PIC_OWN_OVERFLOW) return 0;
    uint32_t cap=(uint32_t)h>>16, k=p->slot+p->aux_u32;
    if(k<cap) {
        *place=(Ib4Slot){(uint32_t)obj,OFF_OBJ_SLOTS+4u*k};
        return 1;
    }
    uint32_t store=rd_u32(o+OFF_OBJ_OVERFLOW);
    if (!store || k-cap>=rd_u32(c+store+OFF_SVA_LEN)) return 0;
    *place=(Ib4Slot){store, OFF_SVA_SLOTS+4u*(k-cap)};
    return 1;
}
IBEX_ALWAYS_INLINE int ib4_get_slot(const uint8_t *c, uint64_t obj, const Pic4 *ic,
                                    int overflow, unsigned kind, uint64_t *out) {
    Ib4Slot place;
    return ib4_own_slot(c,obj,ic,overflow,0,&place) &&
        ib4_unpack(c,c+place.storage+place.offset,kind,0,out);
}
IBEX_ALWAYS_INLINE int ib4_set_slot(VmState *vm, uint8_t *c, uint64_t obj, const Pic4 *ic,
                                    int overflow, unsigned kind, uint64_t input) {
    Ib4Slot place;
    return ib4_own_slot(c,obj,ic,overflow,1,&place) && ib4_pack(vm,c,place,input,kind,0);
}
IBEX_ALWAYS_INLINE int ib4_element(const uint8_t *c, uint64_t obj, uint32_t i,
                                   unsigned kind, uint64_t *out) {
    if ((obj&PTAG_MASK)!=PTAG_OBJECT) return 0;
    const uint8_t *o=c+(uint32_t)obj;
    uint32_t m=rd_u32(o);
    if ((m&(255u|FLAG_ARRAY_HAS_INDEX_PROPS))!=CELL_ARRAY || (m>>16)!=1 ||
        i>=rd_u32(o+OFF_HDR_EXTRA)) return 0;
    uint32_t st=rd_u32(o+OFF_ARR_STORAGE);
    if (!st || i>=rd_u32(c+st+OFF_SVA_LEN)) return 0;
    return ib4_unpack(c,c+st+OFF_SVA_SLOTS+4u*(size_t)i,kind,0,out);
}
IBEX_ALWAYS_INLINE int ib4_element_key(const uint8_t *c, uint64_t obj, uint64_t key,
                                       unsigned kind, uint64_t *out) {
    if (key>=UINT64_C(0x41e0000000000000)) return 0;
    uint32_t i=(uint32_t)u64_to_f64(key);
    return (double)i==u64_to_f64(key) && ib4_element(c,obj,i,kind,out);
}
#endif
