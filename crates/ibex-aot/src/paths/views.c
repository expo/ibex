#ifndef IBEX_AOT_FIXED_VIEW
#define IBEX_AOT_FIXED_VIEW
/* @ref LLP 0037.000#135 — a fixed view's backing can be borrowed for
 * the non-reentrant interval. Never cache its data. Leave before an
 * operation that can detach, resize or collect. */
static __attribute__((noinline,unused)) void ib4_borrow(const VmState *vm,Ib4Layout *data) {
    const uint8_t *c=vm->cage_base;
    for (unsigned i=0;i<data->count;i++) {
        Ib4Layout *p=&data[i];
        if (!vm->dataview_shape_id || (uint32_t)(p->header>>32)!=vm->dataview_shape_id ||
            ((uint32_t)p->header>>16)<3u) continue;
        memcpy(p->fields,c+(uint32_t)p->owner+OFF_OBJ_SLOTS,12);
        uint32_t buffer=p->fields[0], lo=p->fields[1], len=p->fields[2];
        if (!buffer || (buffer&STAG_MASK)!=STAG_OBJECT || (lo&STAG_MASK)!=STAG_SMI ||
            (len&STAG_MASK)!=STAG_SMI || ((lo|len)>>31)) continue;
        const uint8_t *ab=c+buffer;
        const uint8_t *bytes;
        uint32_t n;
        if ((rd_u32(ab)&(FLAG_AB_RESIZABLE|255u))!=CELL_ARRAY_BUFFER ||
            !ept_resolve_buffer_ro(vm,rd_u32(ab+16),&bytes,&n) || !bytes) continue;
        lo>>=3; len>>=3;
        if (lo+len>n || lo+len>rd_u32(ab+OFF_HDR_EXTRA)) continue;
        p->bytes=bytes+lo; p->extent=len;
    }
}

IBEX_ALWAYS_INLINE int ib4_view(const uint8_t *c,const Ib4Layout *p,uint64_t cv,
        uint64_t receiver,uint32_t id,uint64_t off,uint64_t *out) {
    if (!p->bytes || receiver!=p->owner || (cv&PTAG_MASK)!=PTAG_OBJECT ||
        !(uint32_t)cv || off>=UINT64_C(0x41e0000000000000)) return 0;
    const uint8_t *fn=c+(uint32_t)cv;
    if ((rd_u32(fn)&(255u|FLAG_NF_BOUND_PTR))!=CELL_NATIVE_FN || rd_u32(fn+OFF_NF_BOUND_CAP) ||
        rd_u32(fn+OFF_HDR_EXTRA)!=id ||
        memcmp(p->fields,c+(uint32_t)receiver+OFF_OBJ_SLOTS,12)) return 0;
    unsigned ix=(unsigned)u64_to_f64(off);
    unsigned width=(id<=425u)?1u:(id<=427u)?2u:4u;
    if ((double)ix!=u64_to_f64(off) || ix+width>p->extent) return 0;
    const uint8_t *b=p->bytes+ix;
    double value;
    switch (id) {
    case BID_DATAVIEW_GET_INT8: value=(int8_t)b[0]; break;
    case BID_DATAVIEW_GET_UINT8: value=b[0]; break;
    case BID_DATAVIEW_GET_INT16: value=(int16_t)(((unsigned)b[0]<<8)|b[1]); break;
    case BID_DATAVIEW_GET_UINT16: value=((unsigned)b[0]<<8)|b[1]; break;
    case BID_DATAVIEW_GET_INT32: value=(int32_t)__builtin_bswap32(rd_u32(b)); break;
    case BID_DATAVIEW_GET_UINT32: value=__builtin_bswap32(rd_u32(b)); break;
    default: return 0;
    }
    *out=f64_to_u64(value);
    return 1;
}
/* @ref LLP 0037.000.000#3 — a protected view can expose its
 * fixed slice only while no store can change its internal fields. */
static __attribute__((noinline,unused)) int ib4_fixed(const uint8_t *c,
        const Ib4Layout *view, uint32_t fn, unsigned id, const uint8_t *keys, unsigned n) {
    if (!view->bytes || !fn || (rd_u32(c+view->fields[0])&FLAG_AB_SHARED) ||
        (rd_u32(c+fn)&(255u|FLAG_NF_BOUND_PTR))!=CELL_NATIVE_FN ||
        rd_u32(c+fn+OFF_NF_BOUND_CAP) || rd_u32(c+fn+OFF_HDR_EXTRA)!=id) return 0;
    for (unsigned i=0;i<n;++i) {
        if ((keys[i]&128u) && view->slots[i].storage==(uint32_t)view->owner &&
            view->slots[i].offset<OFF_OBJ_SLOTS+12u) return 0;
    }
    return 1;
}
#endif
