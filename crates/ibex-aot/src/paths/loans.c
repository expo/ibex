/* @ref LLP 0037.000.000#3 — retain only a proven fixed slice across
 * non-reentrant calls in this region. No bytes or comparison results
 * are cached. A failed transaction always leaves the region. */
#define IBEX_BORROW_BYTES 1
#ifdef IBEX_AOT_INDEX_VIEWS
#define IBEX_BYTE_SLOTS 32u
#else
#define IBEX_BYTE_SLOTS 16u
#endif
typedef struct {
    uint64_t owner;
    uint8_t *ptr;
    uint32_t extent;
} Ib4Loan;

IBEX_ALWAYS_INLINE int ib4_bytes(const VmState *vm,const uint8_t *c,
        Ib4Loan *loans,unsigned right,uint64_t owner,uint8_t **ptr,uint32_t *n) {
    uint32_t off=(uint32_t)owner;
#ifdef IBEX_AOT_INDEX_VIEWS
    unsigned index=right?IBEX_BYTE_SLOTS:((off*UINT32_C(2654435769))>>27);
#else
    unsigned index=right?IBEX_BYTE_SLOTS:(((off>>3)^(off>>10))&15u);
#endif
    if(loans && loans[index].owner==owner && loans[index].ptr){
        *ptr=loans[index].ptr;
        *n=loans[index].extent;
#ifdef IBEX_CHECK_BORROW
        uint8_t *again;
        uint16_t k;
        uint32_t count;
        if(!RESOLVE(vm,c,owner,0,&again,&count,&k) || (k!=0 && k!=2) ||
            again!=*ptr || count!=*n) __builtin_trap();
#endif
        return 1;
    }
    uint16_t k;
    if(!RESOLVE(vm,c,owner,0,ptr,n,&k)||(k!=0 && k!=2)) return 0;
    if(loans) loans[index]=(Ib4Loan){owner,*ptr,*n};
    return 1;
}
