/* @ref LLP 0037.000#136 — keep the hot polymorphic and shared shape
 * lookups in one call. Never invoke a getter during speculation. */
#ifdef IBEX_AOT_PAIR_RESOLVE
/* Use the complete inlined expansion of a SmallValue in this shared
 * helper. The remaining generated code keeps its compact expansion. */
#undef unpack_sv
#endif
IBEX_ALWAYS_INLINE int ib4_probe_value(const VmState *vm, const uint8_t *c, uint64_t value,
        uint16_t atom, const Pic4 *pic, uint64_t *out) {
    if ((value&PTAG_MASK)!=PTAG_OBJECT) {
        return (value&PTAG_MASK)==PTAG_STRING &&
            inline_pic_get_proto_synth(vm,c,SYNTH_SHAPE_STRING,pic,out);
    }
    const uint8_t *o=c+(uint32_t)value;
    uint64_t h;
    memcpy(&h,o,8);
    uint32_t type=(uint8_t)h;
    if (type!=CELL_OBJECT) {
        uint32_t synth, prototype;
#ifdef IBEX_AOT_PAIR_PROPS
        if (type==CELL_REGEXP) {
            if (rd_u32(o+OFF_RE_PROTO)!=vm->regexp_proto || rd_u32(o+OFF_RE_PROPS)) return 0;
            return inline_pic_get_synth_cell(vm,c,o,h,SYNTH_SHAPE_REGEXP,pic,out);
        }
#endif
        switch (type) {
        case CELL_ARRAY: synth=SYNTH_SHAPE_ARRAY; prototype=vm->array_proto; break;
        case CELL_SET: synth=SYNTH_SHAPE_SET; prototype=vm->set_proto; break;
        case CELL_MAP: synth=SYNTH_SHAPE_MAP; prototype=vm->map_proto; break;
        case CELL_NATIVE_FN:
        case CELL_CLOSURE: synth=SYNTH_SHAPE_FUNCTION; prototype=vm->function_proto; break;
        default: return 0;
        }
        _Static_assert(OFF_ARR_PROTO==OFF_CL_PROTO && OFF_ARR_PROTO==OFF_COLL_PROTO &&
            OFF_ARR_PROPS==OFF_CL_PROPS && OFF_ARR_PROPS==OFF_COLL_PROPS,"receiver layout");
        uint32_t properties=rd_u32(o+OFF_ARR_PROPS);
#ifdef IBEX_AOT_PAIR_PROPS
        if (properties && (type==CELL_NATIVE_FN || type==CELL_CLOSURE || type==CELL_ARRAY)) {
            if (inline_pic_get_own_props(c,properties,pic,out)) return 1;
            uint32_t shape=rd_u32(c+properties+OFF_HDR_EXTRA);
            uint32_t flag=type==CELL_ARRAY?0x80000000u:0x40000000u;
            if (shape>=flag) return 0;
            synth=shape|flag;
        } else
#endif
        if (properties) return 0;
        if (rd_u32(o+OFF_ARR_PROTO)!=prototype) return 0;
        return inline_pic_get_synth_cell(vm,c,o,h,synth,pic,out);
    }

    uint32_t sh=h>>32, cap=(uint32_t)h>>16;
    if (!sh) return 0;
    const PicEntry *p=pic->entries;
    uint32_t ke, slot, aux;
    if (p[0].shape_id==sh) goto found;
    if (p[1].shape_id==sh) { p+=1; goto found; }
    if (p[2].shape_id==sh) { p+=2; goto found; }
    if (p[3].shape_id==sh) { p+=3; goto found; }
    /* @ref LLP 0024#242-property-access — a cold site owes its own walk. */
    if (!p[3].shape_id) return 0;
    {
        uint32_t key=(vm->cur_module_id<<16)|atom;
        const MegaGetEntry *m=vm->mega_get+(((sh*2654435761u)^(key*40503u))&4094u);
        if (m->shape_id!=sh || m->mod_key!=key) {
            ++m;
            if (m->shape_id!=sh || m->mod_key!=key) return 0;
        }
        ke=m->kind_epoch;
        slot=m->slot;
        aux=m->aux_u32;
        goto read;
    }
found:
    ke=p->kind_epoch;
    slot=p->slot;
    aux=p->aux_u32;
read:
    if ((uint8_t)ke==PIC_OWN_INLINE || (uint8_t)ke==PIC_OWN_OVERFLOW)
        return inline_read_own_slot(c,o,cap,slot+((uint8_t)ke==PIC_OWN_OVERFLOW?aux:0),out);
#ifdef IBEX_AOT_PAIR_RESOLVE
    if ((uint8_t)ke==PIC_OWN_GETTER || ((uint8_t)ke==PIC_PROTO_GETTER &&
        (ke>>8)==(vm->proto_epoch&0xffffffu))) {
        const uint8_t *holder=(uint8_t)ke==PIC_OWN_GETTER?o:c+aux;
        uint32_t accessor=aot_read_own_sv(c,holder,rd_u32(holder)>>16,slot);
        if ((accessor&STAG_MASK)!=STAG_CELL) return 0;
        uint32_t getter=rd_u32(c+(accessor&~7u)+16u);
        if (getter==SV_UNDEFINED) { *out=ETAG_UNDEFINED; return 1; }
        if ((getter&STAG_MASK)!=STAG_OBJECT) return 0;
        *out=PTAG_OBJECT|(uint64_t)(getter&~7u);
        return 2;
    }
#endif
    if ((ke>>8)!=(vm->proto_epoch&0xffffffu)) return 0;
    if ((uint8_t)ke==PIC_ABSENT) { *out=ETAG_UNDEFINED; return 1; }
    if ((uint8_t)ke==PIC_PROTO_INLINE) {
        *out=unpack_sv(c,rd_u32(c+aux+OFF_OBJ_SLOTS+4u*slot));
        return 1;
    }
    if ((uint8_t)ke!=PIC_PROTO_OVERFLOW) return 0;
    uint32_t ov=rd_u32(c+aux+OFF_OBJ_OVERFLOW);
    if (!ov || slot>=rd_u32(c+ov+OFF_SVA_LEN)) return 0;
    *out=unpack_sv(c,rd_u32(c+ov+OFF_SVA_SLOTS+4u*slot));
    return 1;
}

#ifdef IBEX_AOT_PAIR_RESOLVE
#define unpack_sv aot_unpack_sv
/* @ref LLP 0037.000#208 — avoid nested preserve_most returns in
 * the unoptimized UBSan build on Apple silicon. This helper is private. */
static __attribute__((noinline,unused))
#ifndef IBEX_AOT_CHECK_FACTS
IBEX_PRESERVE
#endif
AotRes ib4_read_miss(
        const VmState *vm,const uint8_t *c,uint64_t obj,uint16_t atom,const Pic4 *pic) {
    uint64_t v=ETAG_UNDEFINED;
    int hit=ibex_aot_compact_get_by_id(vm,c,obj,atom,pic,&v);
    return (AotRes){v,hit};
}
#endif

#ifdef IBEX_AOT_PAIR_READS
/* @ref LLP 0037.000.000#3 — keep the lookup result and status in
 * registers across the helper call. An accessor is still a lookup,
 * never an invocation. Preserve an untouched destination on a miss. */
static __attribute__((noinline,unused)) IBEX_PRESERVE AotRes ib4_read_pair(
        const VmState *vm,const uint8_t *c,uint64_t obj,uint16_t atom,const Pic4 *pic) {
    uint64_t v=ETAG_UNDEFINED;
    int hit=ib4_probe_value(vm,c,obj,atom,pic,&v);
#ifdef IBEX_AOT_PAIR_RESOLVE
    if (!hit) return ib4_read_miss(vm,c,obj,atom,pic);
#else
    if (!hit) hit=ibex_aot_compact_get_by_id(vm,c,obj,atom,pic,&v);
#endif
    return (AotRes){v,hit};
}

IBEX_ALWAYS_INLINE int ib4_get(
        const VmState *vm,const uint8_t *c,uint64_t obj,
        uint16_t atom,const Pic4 *pic,uint64_t *out) {
    AotRes res=ib4_read_pair(vm,c,obj,atom,pic);
#ifdef IBEX_AOT_AUDIT_READS
    uint64_t check;
    int expected=ibex_aot_compact_get_by_id(vm,c,obj,atom,pic,&check);
    if (expected!=res.status || (expected && check!=res.value)) __builtin_trap();
#endif
    if (res.status) *out=res.value;
    return (int)res.status;
}

IBEX_ALWAYS_INLINE int ib4_get_callable(
        const VmState *vm,const uint8_t *c,uint64_t obj,
        uint16_t atom,const Pic4 *pic,uint64_t *out) {
    AotRes res=ib4_read_pair(vm,c,obj,atom,pic);
    if (res.status!=1) return ibex_aot_get_callee(vm,c,obj,atom,pic,out);
#ifdef IBEX_AOT_AUDIT_READS
    uint64_t check;
    if (!ibex_aot_get_callee(vm,c,obj,atom,pic,&check) || check!=res.value) __builtin_trap();
#endif
    *out=res.value;
    return 1;
}
#else
static __attribute__((noinline,unused)) IBEX_PRESERVE int ib4_get(
        const VmState *vm,const uint8_t *c,uint64_t obj,
        uint16_t atom,const Pic4 *pic,uint64_t *out) {
    if (!ib4_probe_value(vm,c,obj,atom,pic,out))
        return ibex_aot_compact_get_by_id(vm,c,obj,atom,pic,out);
#ifdef IBEX_AOT_AUDIT_READS
    uint64_t check;
    if (ibex_aot_compact_get_by_id(vm,c,obj,atom,pic,&check)!=1 || check!=*out) __builtin_trap();
#endif
    return 1;
}

static __attribute__((noinline,unused)) IBEX_PRESERVE int ib4_get_callable(
        const VmState *vm,const uint8_t *c,uint64_t obj,
        uint16_t atom,const Pic4 *pic,uint64_t *out) {
    if (!ib4_probe_value(vm,c,obj,atom,pic,out))
        return ibex_aot_get_callee(vm,c,obj,atom,pic,out);
#ifdef IBEX_AOT_AUDIT_READS
    uint64_t check;
    if (!ibex_aot_get_callee(vm,c,obj,atom,pic,&check) || check!=*out) __builtin_trap();
#endif
    return 1;
}
#endif
#define ibex_aot_get_callee ib4_get_callable
#define aot_get_callee ib4_get_callable
