#ifndef IBEX_AOT_PATH_LAYOUT
#define IBEX_AOT_PATH_LAYOUT
/* @ref LLP 0037.000.000#3 — each binding belongs to one invocation of
 * a collection-free region. Keep the actual receiver and the logical
 * slot. Read the payload only when executing the guest operation. */
typedef struct {
    Ib4Slot slot;
    uint32_t holder, closure;
} Ib4Method;
typedef struct {
    uint64_t owner, header;
    const Ib4Slot *slots;
    const Ib4Method *methods;
    uint32_t epoch, count;
    Ib4Slot index;
    uint32_t getter_regs, method_count;
#ifdef IBEX_AOT_INDEX_VIEWS
    uint32_t *buckets;
#else
    uint64_t watch;
#endif
    const uint8_t *bytes;
    uint32_t fields[3],extent;
    uint32_t *raw;
    int32_t *numbers;
    Ib4Dense *dense;
    uint64_t *full;
    struct Ib4Group *rows;
#ifdef IBEX_NUMERIC_PARAMS
    Ib4NumericParam *numeric;
#endif
    const int32_t *extents;
#ifdef IBEX_BORROW_BYTES
    Ib4Loan *loans;
#endif
} Ib4Layout;

static __attribute__((noinline,unused)) Ib4Slot
ib4_bind_field(VmState *vm, const Ib4Layout *layout, unsigned fn, unsigned ic) {
    const FuncExecMeta *meta=vm->funcs+fn;
    Ib4Slot miss = {0};
    if (!meta->code || !meta->ics) return miss;
    const PicEntry *p = meta->ics[ic].entries;
    if (!p->shape_id || p->shape_id != (uint32_t)(layout->header >> 32)) return miss;
    uint8_t kind = (uint8_t)p->kind_epoch;
    if (kind != PIC_OWN_INLINE && kind != PIC_OWN_OVERFLOW) return miss;
    uint32_t slot = p->slot + (kind == PIC_OWN_OVERFLOW ? p->aux_u32 : 0u);
    uint32_t owner=(uint32_t)layout->owner, cap=(uint32_t)layout->header >> 16;
    if (slot < cap) return (Ib4Slot){owner, OFF_OBJ_SLOTS + 4u * slot};
    uint32_t ov=rd_u32(vm->cage_base + owner + OFF_OBJ_OVERFLOW);
    if (!ov || slot-cap >= rd_u32(vm->cage_base + ov + OFF_SVA_LEN)) return miss;
    return (Ib4Slot){ov, OFF_SVA_SLOTS + 4u * (slot-cap)};
}

/* @ref LLP 0037.000#134 — bind each derived object independently.
 * The receiver is never substituted for a guest value on a miss. */
IBEX_ALWAYS_INLINE void ib4_init(VmState *vm, Ib4Layout *item, uint64_t value,
                                 const Ib4Slot *offsets, const Ib4Method *methods, unsigned count) {
    item->slots=offsets;
    item->methods=methods;
    item->count=count;
    item->epoch=vm->proto_epoch;
    item->owner=value;
    if ((value&PTAG_MASK)==PTAG_OBJECT && (uint32_t)value &&
        vm->cage_base[(uint32_t)value]==CELL_OBJECT)
        memcpy(&item->header,vm->cage_base+(uint32_t)value,8);
}
static __attribute__((noinline,unused)) void
ib4_derive(VmState *vm, Ib4Layout *item, const Ib4Layout *base, unsigned fn, unsigned ic) {
    Ib4Slot source=ib4_bind_field(vm,base,fn,ic);
    uint64_t object=ETAG_UNDEFINED;
    if (source.storage)
        ib4_unpack(vm->cage_base,vm->cage_base+source.storage+source.offset,16,0,&object);
    ib4_init(vm,item,object,base->slots,base->methods,base->count);
}
/* @ref LLP 0037.000#134 — use a bitset only to rule out aliasing.
 * A collision needs an exact comparison before a structural change.
 * The protected set includes the holders of inherited methods. */
#ifdef IBEX_AOT_INDEX_VIEWS
/* Keep a single table per region even when several roles and methods
 * refer to the same object. A set bit always needs an exact comparison. */
IBEX_ALWAYS_INLINE uint32_t ib4_hash(uint32_t cell) {
    return (cell*UINT32_C(2654435769))>>22;
}
static __attribute__((noinline,unused)) void
ib4_index_watch(Ib4Layout *data, unsigned n, uint32_t *buckets) {
    data->method_count=n;
    data->buckets=buckets;
    for (unsigned i=0;i<data->count+n;i++) {
        uint32_t key=ib4_hash(i<data->count ? (uint32_t)data[i].owner :
            data->methods[i-data->count].holder);
        buckets[key>>5]|=1u<<(key&31u);
    }
}
#else
IBEX_ALWAYS_INLINE uint64_t ib4_bit(uint32_t cell) {
    return UINT64_C(1)<<(((cell>>4)^(cell>>11))&63u);
}
static __attribute__((noinline,unused)) void ib4_watch(Ib4Layout *data, unsigned n) {
    data->method_count=n;
    for (unsigned i=0;i<data->count;i++)
        data->watch|=ib4_bit((uint32_t)data[i].owner);
    for (unsigned i=0;i<n;i++)
        data->watch|=ib4_bit(data->methods[i].holder);
}
#endif
static __attribute__((noinline,unused)) int ib4_overlap(const Ib4Layout *layout,uint64_t value) {
    for (unsigned i=0;i<layout->count;i++) if (layout[i].owner==value) return 1;
    for (unsigned i=0;i<layout->method_count;i++)
        if ((PTAG_OBJECT|layout->methods[i].holder)==value) return 1;
    return 0;
}
IBEX_ALWAYS_INLINE int ib4_aliased(const Ib4Layout *layout,uint64_t value) {
#ifdef IBEX_AOT_INDEX_VIEWS
    uint32_t key=ib4_hash((uint32_t)value);
    return __builtin_expect((layout->buckets[key>>5] & (1u<<(key&31u)))!=0,0) &&
        ib4_overlap(layout,value);
#else
    return __builtin_expect((layout->watch&ib4_bit((uint32_t)value))!=0,0) &&
        ib4_overlap(layout,value);
#endif
}

/* Successful region operations never change descriptors. The layout
 * guard on writes protects this receiver and the epoch protects the
 * lookup chain. Re-read the numeric field on every invocation. */
IBEX_ALWAYS_INLINE int ib4_bound_length(const VmState *vm, const CallFrame *base,
        uint32_t *left, unsigned depth, unsigned regs, uint64_t obj,
        const Ib4Layout *p, uint64_t *out) {
    if (!p->index.storage || obj!=p->owner || vm->proto_epoch!=p->epoch ||
        *left<=1u || vm->aot_depth>IBEX_AOT_MAX_DEPTH-depth || vm->frames_end-base<=depth ||
        vm->reg_stack_end-(base->regs+base->num_regs)<regs+p->getter_regs) return 0;
    uint32_t v=rd_u32(vm->cage_base+p->index.storage+p->index.offset);
    if ((v&STAG_MASK)!=STAG_SMI) return 0;
    --*left;
    *out=f64_to_u64((double)(((int32_t)v>>3)+1));
    return 1;
}

IBEX_ALWAYS_INLINE int ib4_matches(const uint8_t *c, uint64_t obj,
                                  const Ib4Layout *layout, Ib4Slot slot) {
    if (obj != layout->owner || !slot.storage) return 0;
    const uint8_t *o=c+(uint32_t)obj;
    uint64_t h;
    memcpy(&h, o, sizeof(h));
    /* A write barrier can remember an object without altering layout. */
    if ((h ^ layout->header) & ~(uint64_t)FLAG_REMEMBERED) return 0;
    return slot.storage == (uint32_t)obj || (rd_u32(o+OFF_OBJ_OVERFLOW)==slot.storage
        && (slot.offset - OFF_SVA_SLOTS)/4u < rd_u32(c+slot.storage+OFF_SVA_LEN));
}

/* At bind time prove the exact code and module. The primitive fast paths
 * cannot collect, rebind code or edit closure metadata. They can change
 * the receiver, holder or payload. Check the live location on each use. */
static __attribute__((noinline,unused)) void
ib4_bind_method(VmState *vm, const Ib4Layout *layout, unsigned fn, unsigned ic,
                unsigned id, IbexAotFn expected, Ib4Method *method) {
    const FuncExecMeta *meta=vm->funcs+fn;
    if (!meta->code || !meta->ics) return;
    const PicEntry *p=meta->ics[ic].entries;
    if (!p->shape_id || p->shape_id!=(uint32_t)(layout->header >> 32)) return;
    const uint8_t *c=vm->cage_base;
    uint32_t epoch=layout->epoch<<8;
    uint32_t holder=p->aux_u32;
    Ib4Slot slot;
    if (p->kind_epoch==(epoch|PIC_PROTO_INLINE)) {
        slot=(Ib4Slot){holder, OFF_OBJ_SLOTS + 4u*p->slot};
    } else if (p->kind_epoch==(epoch|PIC_PROTO_OVERFLOW)) {
        uint32_t storage=rd_u32(c+holder+OFF_OBJ_OVERFLOW);
        if (!storage || p->slot>=rd_u32(c+storage+OFF_SVA_LEN)) return;
        slot=(Ib4Slot){storage, OFF_SVA_SLOTS + 4u*p->slot};
    } else {
        holder=(uint32_t)layout->owner;
        slot=ib4_bind_field(vm,layout,fn,ic);
        if (!slot.storage) return;
    }
    uint32_t sv=rd_u32(c+slot.storage+slot.offset);
    if ((sv&STAG_MASK)!=STAG_OBJECT || !sv ||
        (expected && !ib4_closure(vm,PTAG_OBJECT|sv,id,expected))) return;
    *method=(Ib4Method){slot,holder,sv};
}

IBEX_ALWAYS_INLINE int ib4_method(VmState *vm, const Ib4Layout *layout,
                                 uint64_t obj, unsigned idx, uint64_t *fn, int watched) {
    const Ib4Method *m=layout->methods+idx;
    const uint8_t *c=vm->cage_base;
    if ((watched<3 && !m->closure) || obj!=layout->owner || layout->epoch!=vm->proto_epoch) return 0;
    if (!watched && rd_u32(c+(uint32_t)obj+OFF_HDR_EXTRA)!=(uint32_t)(layout->header>>32)) return 0;
    Ib4Slot slot=m->slot;
    if (!watched && m->holder!=slot.storage && (rd_u32(c+m->holder+OFF_OBJ_OVERFLOW)!=slot.storage ||
        (slot.offset-OFF_SVA_SLOTS)/4u>=rd_u32(c+slot.storage+OFF_SVA_LEN))) return 0;
    if (watched<2 && rd_u32(c+slot.storage+slot.offset)!=m->closure) return 0;
    *fn=PTAG_OBJECT|m->closure;
    return 1;
}
#endif
