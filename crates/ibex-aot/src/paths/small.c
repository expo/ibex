#ifndef IBEX_AOT_SMALL_INTS
#define IBEX_AOT_SMALL_INTS
/* @ref LLP 0037.000.000#3 — the tagged companion stays available
 * to every recovery point, even after an integer-only computation. */
IBEX_ALWAYS_INLINE uint64_t ib4_box_i(int32_t x) {
    double value=(double)x;
    uint64_t bits;
    memcpy(&bits,&value,8);
    return bits;
}
IBEX_ALWAYS_INLINE int ib4_narrow(uint64_t v,int32_t *out) {
    double x=u64_to_f64(v);
    if (!(x>=-268435456. && x<=268435455.)) return 0;
    int32_t n=(int32_t)x;
    if (v!=ib4_box_i(n)) return 0;
    *out=n;
    return 1;
}
IBEX_ALWAYS_INLINE int ib4_smi_load(const uint8_t *address,int32_t *out,int verify,const uint8_t *c) {
    uint32_t raw=rd_u32(address);
    if ((raw&STAG_MASK)!=STAG_SMI) return 0;
    *out=(int32_t)raw>>3;
    if (verify && ib4_box_i(*out)!=unpack_sv(c,raw)) __builtin_trap();
    return 1;
}
IBEX_ALWAYS_INLINE void ib4_smi_store(uint8_t *address,int32_t n) {
    uint32_t raw=((uint32_t)n<<3)|STAG_SMI;
    memcpy(address,&raw,4);
}
#endif
#ifndef IBEX_AOT_VIEW_METADATA
#define IBEX_AOT_VIEW_METADATA
/* Only the VM's checked synthetic lookup can establish this binding. */
static __attribute__((noinline,unused)) int32_t
ib4_extent(VmState *vm,uint64_t owner,unsigned function,unsigned ic,uint16_t atom) {
    const uint8_t *c=vm->cage_base;
    const FuncExecMeta *f=vm->funcs+function;
    if (!f->code || !f->ics || (owner&PTAG_MASK)!=PTAG_OBJECT ||
        !(uint32_t)owner || c[(uint32_t)owner]!=CELL_TYPED_ARRAY) return -1;
    const Pic4 *pic=f->ics+ic;
    const PicEntry *p=pic->entries;
    unsigned kind=(uint8_t)p->kind_epoch;
    if (p->shape_id!=SYNTH_SHAPE_TYPED_ARRAY ||
        (kind!=PIC_TA_BYTE_LEN && kind!=PIC_TA_BYTE_OFFSET) ||
        (p->kind_epoch>>8)!=(vm->proto_epoch&0xffffffu)) return -1;
    uint64_t result;
    int32_t n;
    if (ibex_aot_compact_get_by_id(vm,c,owner,atom,pic,&result)!=1 ||
        !ib4_narrow(result,&n) || n<0) return -1;
    return n;
}
#endif
