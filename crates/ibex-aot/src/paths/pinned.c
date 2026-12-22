#ifndef IBEX_AOT_PATH_PIN
#define IBEX_AOT_PATH_PIN
/* @ref LLP 0037.000#137 — validate all writable aliases before the
 * first effect. Slots include overflow storage. Keep the actual heap
 * up to date, including barriers, so every exit needs only registers. */
IBEX_ALWAYS_INLINE int ib4_same(Ib4Slot a,Ib4Slot b) {
    return a.storage==b.storage && a.offset==b.offset;
}
static __attribute__((noinline,unused)) int
ib4_pin(const uint8_t *c,Ib4Layout *data,const uint8_t *keys,uint32_t *raw,unsigned n) {
    Ib4Slot seen[96]={{0}};
    const Ib4Slot *slots=data->slots;
    data->raw=raw;
    for (unsigned i=0;i<n;++i) {
        Ib4Slot a=slots[i];
        if (!a.storage) continue;
        unsigned key=keys[i]&127u;
        if (seen[key].storage && !ib4_same(a,seen[key])) return 0;
        seen[key]=a;
        raw[key]=rd_u32(c+a.storage+a.offset);
        if (!(keys[i]&128u)) continue;
        for (unsigned j=0;j<n;++j)
            if ((keys[j]&127u)!=key && ib4_same(a,slots[j])) return 0;
        for (unsigned j=0;j<data->method_count;++j)
            if (ib4_same(a,data->methods[j].slot)) return 0;
    }
    return 1;
}
static __attribute__((noinline,unused)) void
ib4_expand(const uint8_t *c,Ib4Layout *data,const uint8_t *keys,uint64_t *full,unsigned n) {
    data->full=full;
    for (unsigned i=0;i<n;i++) if (data->slots[i].storage) {
        unsigned key=keys[i]&127u;
        full[key]=unpack_sv(c,data->raw[key]);
    }
}
#endif
