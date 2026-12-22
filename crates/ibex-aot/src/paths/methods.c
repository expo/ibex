#ifndef IB4_METHOD_FAMILY
#define IB4_METHOD_FAMILY
_Static_assert(OFF_CL_PROTO == OFF_NF_PROTO && OFF_CL_PROPS == OFF_NF_PROPS, "function receiver layout");
/* @ref LLP 0037.000.000#3 — only the shape discriminator is predicted.
 * Reload the method on each lookup, even if the epoch matches. A miss
 * uses the ordinary lookup before any effect or call-entry charge. */
IBEX_ALWAYS_INLINE uint32_t ib4_method_slot(const VmState *vm, const uint8_t *c, const PicEntry *e, uint32_t shape) {
    if (e->shape_id != shape) return 0;
    uint32_t epoch=vm->proto_epoch<<8;
    if (e->kind_epoch==(epoch|PIC_PROTO_INLINE))
        return rd_u32(c+e->aux_u32+OFF_OBJ_SLOTS+4u*e->slot);
    if (e->kind_epoch!=(epoch|PIC_PROTO_OVERFLOW)) return 0;
    uint32_t store=rd_u32(c+e->aux_u32+OFF_OBJ_OVERFLOW);
    return store && e->slot < rd_u32(c+store+OFF_SVA_LEN)
        ? rd_u32(c+store+OFF_SVA_SLOTS+4u*e->slot) : 0;
}
IBEX_ALWAYS_INLINE uint32_t ib4_own_method(const uint8_t *c, uint64_t v, const PicEntry *e) {
    if ((v&PTAG_MASK)!=PTAG_OBJECT || c[(uint32_t)v]!=CELL_NATIVE_FN) return 0;
    uint32_t props=rd_u32(c+(uint32_t)v+OFF_NF_PROPS);
    if (!props || !e->shape_id || rd_u32(c+props+OFF_HDR_EXTRA)!=e->shape_id) return 0;
    uint32_t kind=(uint8_t)e->kind_epoch;
    if (kind!=PIC_OWN_INLINE && kind!=PIC_OWN_OVERFLOW) return 0;
    return aot_read_own_sv(c,c+props,rd_u32(c+props)>>16,
                           e->slot + (kind==PIC_OWN_OVERFLOW ? e->aux_u32 : 0u));
}
IBEX_ALWAYS_INLINE int ib4_finish_method(const VmState *vm, const uint8_t *c, uint64_t obj,
                        uint16_t atom, const Pic4 *pic, uint64_t *out, uint32_t packed) {
    if (!packed || (packed&STAG_MASK)!=STAG_OBJECT)
        return aot_profiled_method(vm,c,obj,atom,pic,out);
#ifdef IBEX_AOT_AUDIT_READS
    uint64_t check;
    if (!ibex_aot_get_callee(vm,c,obj,atom,pic,&check) || check!=(PTAG_OBJECT|packed)) __builtin_trap();
#endif
    *out=PTAG_OBJECT|packed;
    return 1;
}
#define IB4_METHOD_ARGS const VmState *vm,const uint8_t *c,uint64_t v,uint16_t atom,const Pic4 *ic,uint64_t *out
IBEX_ALWAYS_INLINE int ib4_constructor_method(IB4_METHOD_ARGS) {
    return ib4_finish_method(vm,c,v,atom,ic,out,ib4_own_method(c,v,ic->entries));
}
IBEX_ALWAYS_INLINE int ib4_text_method(IB4_METHOD_ARGS) {
    uint32_t packed=(v&PTAG_MASK)==PTAG_STRING ? ib4_method_slot(vm,c,ic->entries,SYNTH_SHAPE_STRING) : 0;
    return ib4_finish_method(vm,c,v,atom,ic,out,packed);
}
#define IB4_CELL_METHOD(name,test,shape,proto,off,props) \
IBEX_ALWAYS_INLINE int name(IB4_METHOD_ARGS) { \
    uint32_t packed=0; \
    if ((v&PTAG_MASK)==PTAG_OBJECT) { \
        const uint8_t *p=c+(uint32_t)v; \
        if ((test) && !rd_u32(p+props) && rd_u32(p+off)==vm->proto) \
            packed=ib4_method_slot(vm,c,ic->entries,shape); \
    } \
    return ib4_finish_method(vm,c,v,atom,ic,out,packed); \
}
IB4_CELL_METHOD(ib4_array_method,*p==CELL_ARRAY,SYNTH_SHAPE_ARRAY,array_proto,OFF_ARR_PROTO,OFF_ARR_PROPS)
IB4_CELL_METHOD(ib4_map_method,*p==CELL_MAP,SYNTH_SHAPE_MAP,map_proto,OFF_COLL_PROTO,OFF_COLL_PROPS)
IB4_CELL_METHOD(ib4_set_method,*p==CELL_SET,SYNTH_SHAPE_SET,set_proto,OFF_COLL_PROTO,OFF_COLL_PROPS)
IB4_CELL_METHOD(ib4_regexp_method,*p==CELL_REGEXP,SYNTH_SHAPE_REGEXP,regexp_proto,OFF_RE_PROTO,OFF_RE_PROPS)
IB4_CELL_METHOD(ib4_function_method,*p==CELL_CLOSURE || *p==CELL_NATIVE_FN,SYNTH_SHAPE_FUNCTION,function_proto,OFF_CL_PROTO,OFF_CL_PROPS)
#undef IB4_CELL_METHOD
#undef IB4_METHOD_ARGS
#endif
