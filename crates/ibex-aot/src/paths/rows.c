#ifndef IBEX_AOT_PATH_ROWS
#define IBEX_AOT_PATH_ROWS
/* @ref LLP 0037.000#140 — bind a shared shape only if every site
 * agrees, including the put caches. A shape can have several capacities.
 * A failed binding requires more than the maximum possible capacity. */
typedef struct {uint32_t id; uint8_t ic,group;} Ib4Member;
typedef struct Ib4Group {
    uint32_t shape,minimum,offset;
#ifdef IBEX_AOT_ROW_STAMP
    uint64_t stamp;
#endif
} Ib4Group;
static __attribute__((noinline,unused)) void
ib4_rows(const VmState *vm,Ib4Layout *data,Ib4Group *rows,const Ib4Member *members,unsigned n) {
    data->rows=rows;
    for(unsigned i=0;i<n;i++) {
        Ib4Member at=members[i];
        Ib4Group *group=rows+at.group;
        const FuncExecMeta *f=vm->funcs+at.id;
        if (!f->code || !f->ics) {group->minimum=65536u;continue;}
        const PicEntry *p=f->ics[at.ic].entries;
        if(i==at.group) group->shape=p->shape_id;
        if (!p->shape_id || p->shape_id!=group->shape ||
            (uint8_t)p->kind_epoch!=PIC_OWN_INLINE || p->slot>=65535u) {
            group->minimum=65536u;
            continue;
        }
        if (group->minimum<=p->slot) group->minimum=p->slot+1u;
        rows[i].offset=OFF_OBJ_SLOTS+4u*p->slot;
    }
}

/* @ref LLP 0037.000.000#3 — no successful operation in the region
 * may reshape a protected owner or holder. If a writable group could
 * contain one, decline that group before loading any of its fields. */
static __attribute__((noinline,unused)) void
ib4_disjoint(const uint8_t *c,const Ib4Layout *layout,Ib4Group *group) {
    for (unsigned i=0;i<layout->count;i++)
        if ((uint32_t)(layout[i].header>>32)==group->shape) group->minimum=65536u;
    for (unsigned i=0;i<layout->method_count;i++) {
        uint32_t holder=layout->methods[i].holder;
        if (holder && rd_u32(c+holder+OFF_HDR_EXTRA)==group->shape) group->minimum=65536u;
    }
}

#ifdef IBEX_AOT_ROW_STAMP
/* @ref LLP 0037.000.000#3 — remember the complete admitted header
 * after checking the capacity and every write restriction. Only the
 * remembered bit can change independently of the layout and flags. */
static __attribute__((noinline,unused)) int ib4_admit(Ib4Group *group, uint64_t h) {
    uint32_t mask=255u|FLAG_FROZEN|FLAG_IMMUTABLE_PROTO|FLAG_NON_EXTENSIBLE;
    if (((uint32_t)h&mask)!=CELL_OBJECT || (uint32_t)(h>>32)!=group->shape ||
        ((uint32_t)h>>16)<group->minimum) return 0;
    group->stamp=h;
    return 1;
}
#endif
IBEX_ALWAYS_INLINE int ib4_row(const uint8_t *c,uint64_t value,Ib4Group *group,
                              uint32_t offset,int write,Ib4Slot *out) {
    if ((value&PTAG_MASK)!=PTAG_OBJECT) return 0;
    uint64_t h;
    memcpy(&h,c+(uint32_t)value,8);
#ifdef IBEX_AOT_ROW_STAMP
    h&=~(uint64_t)FLAG_REMEMBERED;
    if (__builtin_expect(h!=group->stamp || !h,0) && !ib4_admit(group,h)) return 0;
#else
    uint32_t mask=write?FLAG_FROZEN|FLAG_IMMUTABLE_PROTO|FLAG_NON_EXTENSIBLE:0;
    if (((uint32_t)h&(255u|mask))!=CELL_OBJECT || (uint32_t)(h>>32)!=group->shape ||
        ((uint32_t)h>>16)<group->minimum) return 0;
#endif
    *out=(Ib4Slot){(uint32_t)value,offset};
    return 1;
}
#endif
