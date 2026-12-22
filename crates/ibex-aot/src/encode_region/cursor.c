#ifndef IB4_CURSOR_H
#define IB4_CURSOR_H
/* @ref LLP 0037.000.000#3 — a block may stage only contiguous writes
 * to one private fixed view and one immediate position. No callback,
 * allocation, GC or read of a backing may cross the pending writes. */
typedef struct {
    uint64_t self, seen, text, view;
    uint32_t writer, capacity, index, pending, extra;
    uint64_t cost;
    double threshold;
    uint8_t *pos, *data;
    uint32_t setters[16];
    uint8_t buf[128];
} Ib4Cursor;

static inline int ib4_cursor_bind(VmState *vm, Ib4Cursor *s, uint8_t *pos, uint64_t view) {
    if (s->pos) return s->pos==pos && s->view==view;
    const uint8_t *c=vm->cage_base;
    uint32_t packed=rd_u32(pos);
    if ((packed&STAG_MASK)!=STAG_SMI || packed>>31 || (view&PTAG_MASK)!=PTAG_OBJECT ||
        !vm->dataview_shape_id || view==s->self) return 0;
    const uint8_t *dv=c+(uint32_t)view;
    if (*dv!=CELL_OBJECT || rd_u32(dv+OFF_HDR_EXTRA)!=vm->dataview_shape_id ||
        (rd_u32(dv)>>16)<3u) return 0;
    uint32_t base=rd_u32(dv+OFF_OBJ_SLOTS);
    uint32_t off=rd_u32(dv+OFF_OBJ_SLOTS+4), len=rd_u32(dv+OFF_OBJ_SLOTS+8);
    if (!base || (base&STAG_MASK) || (off&STAG_MASK)!=STAG_SMI ||
        (len&STAG_MASK)!=STAG_SMI || ((off|len)>>31)) return 0;
    const uint8_t *backing=c+base;
    off>>=3; len>>=3;
    uint32_t extent;
    uint8_t *data;
    if ((rd_u32(backing)&(255u|FLAG_AB_RESIZABLE|FLAG_AB_SHARED))!=CELL_ARRAY_BUFFER ||
        off+len>rd_u32(backing+OFF_HDR_EXTRA) ||
        !ept_resolve_buffer_rw(vm,rd_u32(backing+OFF_AB_EPT),&data,&extent) || off+len>extent)
        return 0;
    s->data=data+off; s->view=view; s->pos=pos;
    s->index=packed>>3; s->capacity=len;
    return 1;
}

static inline int ib4_cursor_room(const Ib4Cursor *s, uint32_t width) {
    return s->pending+width<=sizeof(s->buf) && s->index+s->pending+width<=s->capacity;
}

static inline int ib4_cursor_read(VmState *vm, const Ib4Cursor *s, uint64_t obj,
                                  const Pic4 *pic, uint64_t *out) {
    if (obj!=s->self) return 0;
    uint8_t *o=vm->cage_base+(uint32_t)obj;
    uint8_t *slot=ibex_encode_slot(o,rd_u32(o+OFF_HDR_EXTRA),rd_u32(o)>>16,pic);
    if (slot && slot!=s->pos) {
        uint32_t v=rd_u32(slot); if (v==SV_EMPTY) return 0;
        *out=unpack_sv(vm->cage_base,v); return 1;
    }
    if (slot) {
        *out=f64_to_u64((double)(s->index+s->pending));
        return 1;
    }
    return inline_pic_get_obj(vm,vm->cage_base,obj,pic,out);
}

static inline int ib4_cursor_integer(VmState *vm, uint64_t obj, uint16_t atom,
                                     const Pic4 *pic, uint64_t arg, uint64_t *out) {
    const uint8_t *c=vm->cage_base;
    uint64_t fn;
    if ((obj&PTAG_MASK)!=PTAG_OBJECT || c[(uint32_t)obj]!=CELL_NATIVE_FN ||
        ibex_aot_compact_get_by_id(vm,c,obj,atom,pic,&fn)!=1 ||
        !ibex_encode_builtin(c,fn,BID_NUMBER_IS_SAFE_INTEGER)) return 0;
    double d=u64_to_f64(arg);
    *out=arg<FIRST_TAG_BITS && fabs(d)<=9007199254740991.0 && d==__builtin_trunc(d)
         ? ETAG_TRUE : ETAG_FALSE;
    return 1;
}

/* The caller has checked the original two-argument call and hence
 * big-endian order. Keep the VM conversion rules, including negative zero. */
static inline void ib4_cursor_store(uint8_t *p,uint32_t bid,uint64_t v) {
    double d=u64_to_f64(v);
    if (bid<=BID_DATAVIEW_SET_UINT8) {
        *p=(uint8_t)(uint32_t)js_to_i32(d);
    } else if (bid<=BID_DATAVIEW_SET_UINT16) {
        uint16_t x=__builtin_bswap16((uint16_t)(uint32_t)js_to_i32(d));
        memcpy(p,&x,2);
    } else if (bid<=BID_DATAVIEW_SET_UINT32) {
        uint32_t x=__builtin_bswap32((uint32_t)js_to_i32(d));
        memcpy(p,&x,4);
    } else if (bid==BID_DATAVIEW_SET_FLOAT32) {
        float f=f64_to_f32_safe(d); uint32_t x;
        memcpy(&x,&f,4); x=__builtin_bswap32(x); memcpy(p,&x,4);
    } else {
        uint64_t x=__builtin_bswap64(v);
        memcpy(p,&x,8);
    }
}
#endif
