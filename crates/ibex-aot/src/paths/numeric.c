#ifndef IBEX_NUMERIC_PARAMS
#define IBEX_NUMERIC_PARAMS
/* @ref LLP 0037.000#175 — bind property locations separately for
 * each argument. The same shape can appear with another capacity. */
typedef struct {
    uint32_t shape, minimum;
    uint16_t slot[8];
} Ib4NumericLayout;
typedef struct {
    Ib4NumericLayout layouts[2];
#ifdef IBEX_HOLD_FIELDS
    uint64_t owner;
    double values[8];
#endif
} Ib4NumericParam;

static __attribute__((noinline,unused)) const Ib4NumericLayout *
ib4_bind_numeric(Ib4NumericParam *cache, uint32_t shape, uint32_t cap,
                 const Pic4 *ics,const uint8_t *sites, unsigned n) {
    Ib4NumericLayout fresh={.shape=shape};
    for (unsigned i=0;i<n;i++) {
        const PicEntry *p=ics[sites[i]].entries;
        unsigned j=0;
        while (j<4 && p[j].shape_id!=shape) j++;
        if (j==4 || (uint8_t)p[j].kind_epoch!=PIC_OWN_INLINE || p[j].slot>=cap) return NULL;
        fresh.slot[i]=(uint16_t)p[j].slot;
        if (p[j].slot>=fresh.minimum) fresh.minimum=p[j].slot+1;
    }
    Ib4NumericLayout *result=cache->layouts+(cache->layouts[0].shape!=0);
    *result=fresh;
    return result;
}

IBEX_ALWAYS_INLINE const Ib4NumericLayout *ib4_numeric_shape(
    Ib4NumericParam *cache, const uint8_t *c, uint64_t v, const Pic4 *ics, const uint8_t *sites, unsigned n) {
    if ((v&PTAG_MASK)!=PTAG_OBJECT) return NULL;
    uint64_t header;
    memcpy(&header,c+(uint32_t)v,8);
    uint32_t shape=header>>32, cap=(uint32_t)header>>16;
    if ((uint8_t)header!=CELL_OBJECT || !shape) return NULL;
    const Ib4NumericLayout *p=cache->layouts;
    if (p[0].shape==shape && p[0].minimum<=cap) return p;
    if (p[1].shape==shape && p[1].minimum<=cap) return p+1;
    return ib4_bind_numeric(cache,shape,cap,ics,sites,n);
}

IBEX_ALWAYS_INLINE int ib4_numeric_field(const uint8_t *c, uint64_t v, uint16_t slot, double *out) {
    uint32_t sv=rd_u32(c+(uint32_t)v+OFF_OBJ_SLOTS+4u*slot);
    if ((sv&STAG_MASK)==STAG_SMI) {
        *out=(double)((int32_t)sv>>3);
        return 1;
    }
    if ((sv&STAG_MASK)!=STAG_BOXED_DOUBLE) return 0;
    memcpy(out,c+(sv&~7u)+8,8);
    return 1;
}

#ifdef IBEX_HOLD_FIELDS
/* @ref LLP 0037.000#242 — validate all plain own numbers before
 * publishing the owner. Misses can run the original short-circuit path. */
IBEX_ALWAYS_INLINE int ib4_hold_values(Ib4NumericParam *arg, const uint8_t *c,
        uint64_t value, const Pic4 *ics, const uint8_t *sites, unsigned n) {
    if (arg->owner && arg->owner==value) return 1;
    const Ib4NumericLayout *group=ib4_numeric_shape(arg,c,value,ics,sites,n);
    if (!group) return 0;
    arg->owner=0;
    for (unsigned i=0;i<n;i++)
        if (!ib4_numeric_field(c,value,group->slot[i],&arg->values[i])) return 0;
    arg->owner=value;
    return 1;
}
#endif
#endif
