/* @ref LLP 0037.000#132 — training interpreter only. A result is
 * observed on immediate fallthrough in the original frame. Skip fused
 * operations, implicit guest calls, reentry, jumps and cold returns. */
#ifdef IBEX_PGO_VALUES
#include "ibex_isa_gen.h"
extern void ibex_profile_values(VmState *, uint32_t, uint32_t, uint64_t, uint32_t);

typedef struct {
    const uint8_t *next;
    const CallFrame *frame;
    uint32_t id, pc, dst;
    uint64_t masks;
} ProfilePending;

static inline uint32_t training_kind(const uint8_t *cage, uint64_t v) {
    if (v<FIRST_TAG_BITS) {
        double d=u64_to_f64(v);
        if (v!=UINT64_C(0x8000000000000000) && d>=-268435456.0 &&
            d<=268435455.0 && (double)(int32_t)d==d) return 1;
        return 2;
    }
    if ((v&PTAG_MASK)==PTAG_STRING) return 4;
    if (v==ETAG_TRUE || v==ETAG_FALSE) return 8;
    if ((v&PTAG_MASK)==PTAG_OBJECT) {
        /* Only follow verified input registers. Results supply tags. */
        if (cage && (uint32_t)v) {
            switch (cage[(uint32_t)v]) {
            case CELL_OBJECT: return 32;
            case CELL_ARRAY: return 64;
            case CELL_TYPED_ARRAY: return 128;
            }
        }
        return 16;
    }
    if ((v&PTAG_MASK)==PTAG_CELL) return 256;
    if ((v&ETAG_MASK)==ETAG_SYMBOL) return 512;
    if (v==ETAG_UNDEFINED) return 1024;
    if (v==ETAG_NULL) return 2048;
    return 4096;
}

static __attribute__((unused,noinline)) void profile_operation(VmState *vm, CallFrame *fp,
        const uint8_t *ip, const uint64_t *regs, ProfilePending *p) {
    if (p->next) {
        if (p->next==ip && p->frame==fp && p->id==fp->fn_id && vm->cur_module_id==0)
            ibex_profile_values(vm,p->id,p->pc,p->masks | ((uint64_t)training_kind(NULL,regs[p->dst])<<32),0);
        p->next=NULL;
    }
    if (vm->cur_module_id || fp->fn_id>=vm->num_funcs) return;
    uint8_t a=0, b=0;
    int result=1;
    switch (*ip) {
    case OP_ADD: case OP_ADD_N: case OP_SUB: case OP_MUL: case OP_DIV:
    case OP_BIT_AND: case OP_GET_BY_VAL: a=2; b=3; break;
    case OP_GET_BY_ID: case OP_GET_BY_ID8: case OP_GET_LENGTH:
    case OP_GET_BY_IDX: case OP_GET_BY_IDX16: case OP_LOAD_CELL:
    case OP_INC_DEC: a=2; break;
    case OP_GET_UPVAL: break;
    case OP_PUT_BY_ID: case OP_PUT_BY_ID8: case OP_PUT_BY_IDX:
    case OP_PUT_BY_IDX16: case OP_PUT_BY_VAL: a=1; b=2; result=0; break;
    default: return;
    }
    uint64_t masks=a ? training_kind(vm->cage_base,regs[ip[a]]) : 0;
    if (b) masks|=(uint64_t)training_kind(vm->cage_base,regs[ip[b]])<<16;
    uint32_t pc=(uint32_t)(ip-vm->funcs[fp->fn_id].code);
    if (result) {
        *p=(ProfilePending){ip+OP_LENGTHS[*ip],fp,fp->fn_id,pc,ip[1],masks};
    } else {
        if (*ip==OP_PUT_BY_VAL) masks|=(uint64_t)training_kind(vm->cage_base,regs[ip[3]])<<32;
        ibex_profile_values(vm,fp->fn_id,pc,masks,0);
    }
}

static inline void profile_native_target(VmState *vm, const CallFrame *fp, uint32_t pc, uint64_t fn) {
    uint32_t bid=0;
    if ((fn&PTAG_MASK)==PTAG_OBJECT && (uint32_t)fn) {
        const uint8_t *p=vm->cage_base+(uint32_t)fn;
        if (*p==CELL_NATIVE_FN && !(rd_u32(p)&FLAG_NF_BOUND_PTR) && !rd_u32(p+OFF_NF_BOUND_CAP))
            bid=rd_u32(p+OFF_HDR_EXTRA);
    }
    /* Zero also records a competing guest, bound or other target. */
    ibex_profile_values(vm, fp->fn_id, pc, 0, bid);
}

#define DECLARE_VALUE_PROFILE ProfilePending pending_values={0};
#define PROFILE_VALUES(code) if (*ip==(code)) profile_operation(vm,fp,ip,regs,&pending_values);
#else
#define DECLARE_VALUE_PROFILE
#define PROFILE_VALUES(code)
#endif
