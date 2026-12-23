/* Calls between modules, without a general Rust entry.
 * @ref LLP 0019.003#3-built-in-identity-and-discovery — every built-in lives
 * in a shim module, so each call to one, and each callback, changes modules. */
#include "dispatch_abi.h"
#include "dispatch_fast_inline.h"

extern int32_t ibex_dispatch_enter(
    VmState *vm, const uint8_t *ip, uint64_t *regs, uint8_t *cage, Pic4 *ics, uint32_t budget);
extern int ibex_try_fn_call_fast(
    VmState *vm, uint8_t *cage, CallFrame *fp, uint64_t *regs, Pic4 *ics,
    const uint8_t *ret_ip, uint8_t dst, uint64_t target,
    const uint64_t *call_args, uint32_t call_argc, int is_apply,
    CallFrame **out_nxt, const uint8_t **out_code, uint64_t *out_native_res);

/* The caller's module state (lockstep with `slow_calls::ModuleEntry`). */
typedef struct { uintptr_t window[3]; void *tables[5]; uint32_t counts[4], module, pause; } ModuleEntry;
extern const FuncExecMeta *ibex_enter_module(VmState *, uint32_t module, uint32_t id, ModuleEntry *);
extern void ibex_leave_module(VmState *, const ModuleEntry *, int32_t status);

/* 0 = not handled, nothing changed. 1 = returned. 2 = stopped, see vm->status. */
int ibex_try_module_call(
    VmState *vm, uint8_t *cage, CallFrame *fp, uint64_t target, uint64_t this_v,
    const uint64_t *args, uint32_t argc, int forward, uint32_t *io_budget, uint64_t *out
) {
#ifdef IBEX_JIT
    (void)vm; (void)cage; (void)fp; (void)target; (void)this_v; (void)args; (void)argc;
    (void)forward; (void)io_budget; (void)out;
    return 0;
#else
    if ((target & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *cl = cage + (uint32_t)target;
    uint64_t header; memcpy(&header, cl, 8);
    uint32_t module; memcpy(&module, cl + OFF_CL_MOD_ID, 4);
    if ((uint8_t)header != CELL_CLOSURE || module == vm->cur_module_id) return 0;
    uint32_t id = (uint32_t)(header >> 32);
    ModuleEntry entry;
    const FuncExecMeta *fm = ibex_enter_module(vm, module, id, &entry);
    if (!fm) return 0;

    CallFrame *next = fp + 1;
    uint64_t *regs = fp->regs + fp->num_regs;
    if (forward) {
        /* Function.prototype.call and apply already know every argument form. */
        const uint8_t *code; uint64_t unused;
        if (ibex_try_fn_call_fast(vm, cage, fp, fp->regs, NULL, vm->cur_ip + 1, 0, target,
                                  args, argc, forward == 2, &next, &code, &unused) != 1) {
            ibex_leave_module(vm, &entry, DISPATCH_OK);
            return 0;
        }
        next->saved_regs = NULL;
    } else {
        uint32_t size = argc > fm->num_regs ? argc : fm->num_regs;
        if (size > UINT16_MAX || next >= vm->frames_end || (size_t)(vm->reg_stack_end - regs) < size) {
            ibex_leave_module(vm, &entry, DISPATCH_OK);
            return 0;
        }
        for (uint32_t i = 0; i < argc; i++) regs[i] = args[i];
        if (argc < size) fill_undef_regs(regs, argc, (uint16_t)size);
        *next = (CallFrame){ .saved_ip = vm->cur_ip + 1, .regs = regs, .closure = target,
            .this_val = this_v, .fn_id = id, .num_regs = (uint16_t)size, .argc = argc, .mod_id = module };
    }

    CallFrame *entry_fp = vm->entry_fp;
    const uint8_t *cur_ip = vm->cur_ip;
    vm->fp = vm->entry_fp = next;
    vm->cur_ip = fm->code;
    vm->status = DISPATCH_OK;
    int32_t status = ibex_dispatch_enter(vm, fm->code, next->regs, cage, fm->ics, *io_budget);
    *io_budget = vm->fuel_budget_left;
    *out = vm->return_val;
    ibex_leave_module(vm, &entry, status);
    vm->entry_fp = entry_fp;
    vm->fp = fp;
    vm->cur_ip = cur_ip;
    if (status == DISPATCH_OK) return 1;
    vm->status = status;
    return 2;
#endif
}

/* Give a new object its private record. The slow path stores the shape
 * change in the read cache under a tagged brand shape, which no read matches.
 * @ref LLP 0010#layer-0-vm--compiler-prerequisites-ibex-heap-ibex-bc-ibex-vm-ibex-compile-ibex-aot — private brand slots */
int ibex_try_private_brand_init(
    VmState *vm, uint8_t *cage, uint64_t brand_v, uint64_t target_v, uint64_t *out_val
) {
    if ((brand_v & PTAG_MASK) != PTAG_OBJECT || (target_v & PTAG_MASK) != PTAG_OBJECT) return 0;
    uint8_t *target = cage + (uint32_t)target_v;
    uint64_t bhdr, thdr;
    memcpy(&bhdr, cage + (uint32_t)brand_v, 8);
    memcpy(&thdr, target, 8);
    if (((uint32_t)bhdr & 0xffu) != CELL_OBJECT
        || ((uint32_t)thdr & (0xffu | FLAG_FROZEN | FLAG_NON_EXTENSIBLE)) != CELL_OBJECT) return 0;
    uint32_t bs = (uint32_t)(bhdr >> 32) | PRIV_BRAND_INIT, ts = (uint32_t)(thdr >> 32);
    const PrivBrandEntry *pe = &vm->priv_brand_cache[((bs * 2654435761u) ^ (ts * 40503u)) & 63u];
    if (pe->brand_shape != bs || pe->target_shape != ts || pe->slot >= ((uint32_t)thdr >> 16)
        || vm->gc_stress || vm->null_proto_shape_id == 0u || vm->nursery_ptr + 32u > vm->nursery_end) return 0;
    uint32_t off = vm->nursery_ptr;
    vm->nursery_ptr = off + 32u;
    uint64_t w0 = (uint64_t)(CELL_OBJECT | (4u << 16)) | ((uint64_t)vm->null_proto_shape_id << 32);
    uint64_t w1 = 0ull, w2 = (uint64_t)SV_EMPTY | ((uint64_t)SV_EMPTY << 32);
    memcpy(cage + off, &w0, 8);
    memcpy(cage + off + 8, &w1, 8);
    memcpy(cage + off + 16, &w2, 8);
    memcpy(cage + off + 24, &w2, 8);
    memcpy(target + 4, &pe->new_shape, 4);
    memcpy(target + 16 + (size_t)pe->slot * 4u, &off, 4);
    check_write_barrier(vm, cage, (uint32_t)target_v, off);
    *out_val = PTAG_OBJECT | (uint64_t)off;
    return 1;
}
