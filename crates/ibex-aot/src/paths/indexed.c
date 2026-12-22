IBEX_ALWAYS_INLINE int ib4_key_hit(const VmState *vm, const uint8_t *c, uint64_t value,
                                   uint64_t key, uint64_t *out) {
#ifdef IB4_CHECK_KEY
    uint64_t expected;
    if (!ibex_aot_compact_get_by_val(vm,c,value,key,&expected) || *out!=expected) __builtin_trap();
#else
    (void)vm;(void)c;(void)value;(void)key;(void)out;
#endif
    return 1;
}

IBEX_ALWAYS_INLINE int ib4_key_name(VmState *vm, uint8_t *c, uint64_t value,
                                    uint64_t key, uint64_t *out) {
    uint64_t pair[] = {value,key};
    return inline_try_reflect_get_fast(vm,c,pair,2u,out) && ib4_key_hit(vm,c,value,key,out);
}

IBEX_ALWAYS_INLINE int ib4_key_symbol(VmState *vm, uint8_t *c, uint64_t value,
                                      uint64_t key, uint64_t *out) {
    if ((value&PTAG_MASK)!=PTAG_OBJECT || (key&ETAG_MASK)!=ETAG_SYMBOL || (uint32_t)key>=0x7fffffffu)
        return 0;
    const uint8_t *o=c+(uint32_t)value;
    uint32_t shape=rd_u32(o+4);
    if (*o!=CELL_OBJECT || !shape || shape==vm->iter_obj_shape) return 0;
    return ibex_aot_try_mega_get_key(vm,c,o,shape,rd_u32(o)>>16,(uint32_t)key|0x80000000u,out)==1 &&
           ib4_key_hit(vm,c,value,key,out);
}

IBEX_ALWAYS_INLINE int ib4_key_char(VmState *vm,uint8_t *c,uint64_t v,uint64_t key,uint64_t *out) {
    if ((v&PTAG_MASK)!=PTAG_STRING || key>=UINT64_C(0x41e0000000000000)) return 0;
    double x=u64_to_f64(key);
    uint32_t i=(uint32_t)x;
    const uint8_t *obj=c+(uint32_t)v,*p;
    uint32_t meta=rd_u32(obj),len,bytes;
    if (x!=(double)i || (meta&FLAG_TWO_BYTE) || !str_raw_view(vm,c,obj,meta,&p,&len,&bytes) ||
        i>=len || p[i]>=128u || !vm->ascii_chars[p[i]]) return 0;
    *out=PTAG_STRING|vm->ascii_chars[p[i]];
    return ib4_key_hit(vm,c,v,key,out);
}

IBEX_ALWAYS_INLINE int ib4_key_typed(VmState *vm,uint8_t *c,uint64_t v,uint64_t key,uint64_t *out) {
    if ((v&PTAG_MASK)!=PTAG_OBJECT || key>=UINT64_C(0x41e0000000000000)) return 0;
    const uint8_t *obj=c+(uint32_t)v;
    double x=u64_to_f64(key);
    uint32_t i=(uint32_t)x;
#ifdef IB4_CHECK_KEY
    if (*obj==CELL_TYPED_ARRAY && (rd_u32(c+rd_u32(obj+OFF_TA_BUFFER))&FLAG_AB_SHARED)) return 0;
#endif
    return x==(double)i && *obj==CELL_TYPED_ARRAY && i<rd_u32(obj+4) &&
           inline_ta_get(vm,c,obj,rd_u32(obj),i,out) && ib4_key_hit(vm,c,v,key,out);
}
