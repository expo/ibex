/* @ref LLP 0037.000#111 — restore a failed region before repeating a guest call. */
/* A journal spans only direct checked calls, SMI writes, and non-collecting
 * byte-to-string allocation. All exits except a verified return replay the
 * original edge after undo. An already-evaluated method lookup stays live. */
extern int32_t ibex_aot_try_collect_bytes(VmState *,const CallFrame *,uint64_t,uint64_t,uint64_t *);
typedef struct {
    ActIndex index;
    ActReset reset;
    uint64_t stack,top;
    uint32_t function,atom;
} TxCache;
typedef struct {
    TxCache *cache;
#ifdef IBEX_BORROW_BYTES
    Ib4Loan *loans;
#endif
    uint8_t *address[4];
    uint32_t saved[4];
    unsigned count;
} TxJournal;

IBEX_ALWAYS_INLINE uint8_t *tx_slot(uint8_t *c,uint8_t *o,uint32_t shape,uint32_t capacity,const PicEntry *p) {
    if (!shape || p->shape_id!=shape) return NULL;
    uint32_t pos=p->slot;
    if ((uint8_t)p->kind_epoch==PIC_OWN_OVERFLOW) {
        if (p->aux_u32>UINT32_MAX-pos) return NULL;
        pos+=p->aux_u32;
    } else if ((uint8_t)p->kind_epoch!=PIC_OWN_INLINE) return NULL;
    if(pos<capacity) return o+OFF_OBJ_SLOTS+4u*pos;
    uint32_t overflow=rd_u32(o+OFF_OBJ_OVERFLOW);
    pos-=capacity;
    if (!overflow || pos>=rd_u32(c+overflow+OFF_SVA_LEN)) return NULL;
    return c+overflow+OFF_SVA_SLOTS+4u*pos;
}

IBEX_ALWAYS_INLINE int tx_store(TxJournal *j, uint8_t *c, uint64_t receiver,
                               const Pic4 *cache, uint64_t value) {
    if (j->count==4u || (receiver&PTAG_MASK)!=PTAG_OBJECT ||
        value>f64_to_u64(268435455.0)) return 0;
    uint8_t *o=c+(uint32_t)receiver;
    uint32_t meta=rd_u32(o);
    if ((meta&(255u|FLAG_FROZEN|FLAG_IMMUTABLE_PROTO|FLAG_NON_EXTENSIBLE|FLAG_OBJ_NON_CONFIG))!=CELL_OBJECT) return 0;
    uint8_t *slot=tx_slot(c,o,rd_u32(o+OFF_HDR_EXTRA),meta>>16,cache->entries);
    if(!slot)return 0;
    uint32_t v=(uint32_t)u64_to_f64(value);
    if ((double)v!=u64_to_f64(value)) return 0;

    if (j->cache->stack && (j->cache->stack==receiver ||
        j->cache->index.base.method.holder==(uint32_t)receiver)) j->cache->stack=0;
    j->address[j->count]=slot;
    j->saved[j->count++]=rd_u32(slot);
    v=(v<<3)|STAG_SMI;
    memcpy(slot,&v,4);
    return 1;
}

static __attribute__((noinline,cold,unused)) void tx_rollback(TxJournal *j) {
    while(j->count) {
        unsigned i=--j->count;
        memcpy(j->address[i],&j->saved[i],4);
    }
}

IBEX_ALWAYS_INLINE int tx_collect(VmState *vm, uint64_t closure,
    uint64_t a0,uint64_t a1,uint64_t a2,uint64_t layout,uint64_t names,
    uint32_t *left,uint64_t *result) {
    uint64_t regs[3]={a0,a1,a2};
    CallFrame temp={.regs=regs,.closure=closure,.mod_id=vm->cur_module_id};
    uint32_t original=vm->fuel_budget_left;
    vm->fuel_budget_left=*left;
    int ok=ibex_aot_try_collect_bytes(vm,&temp,layout,names,result);
    *left=vm->fuel_budget_left;
    vm->fuel_budget_left=original;
    return ok;
}
IBEX_ALWAYS_INLINE int tx_read(const VmState *vm,uint64_t r,const Pic4 *cache,uint16_t atom,uint64_t *out) {
    if((r&PTAG_MASK)!=PTAG_OBJECT)return 0;
    uint8_t *c=vm->cage_base, *o=c+(uint32_t)r;
    if (*o!=CELL_OBJECT) return *o==CELL_TYPED_ARRAY && ibex_aot_compact_get_by_id(vm,c,r,atom,cache,out)==1;
    uint32_t shape=rd_u32(o+OFF_HDR_EXTRA);
    const PicEntry *p=cache->entries;
    if (!shape || p->shape_id!=shape)return 0;
    if ((uint8_t)p->kind_epoch==PIC_OWN_INLINE || (uint8_t)p->kind_epoch==PIC_OWN_OVERFLOW) {
        uint8_t *s=tx_slot(c,o,shape,rd_u32(o)>>16,p);
        if(!s)return 0;
        *out=unpack_sv(c,rd_u32(s));return 1;
    }
    ActMethod m;
    if(!act_method(vm,shape,cache,&m))return 0;
    *out=PTAG_OBJECT|m.value;return 1;
}
