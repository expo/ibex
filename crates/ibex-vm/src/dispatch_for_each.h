/* @ref LLP 0037.000#231 — the saved instruction selects the return
 * continuation. A Proxy read and an array call have disjoint opcodes. */
#ifndef IBEX_DISPATCH_FOR_EACH_H
#define IBEX_DISPATCH_FOR_EACH_H

extern _Bool ibex_begin_for_each(VmState *, uint64_t, uint64_t, uint64_t, uint64_t, uint8_t) IBEX_COLD;
extern _Bool ibex_advance_for_each(VmState *) IBEX_COLD;

static inline uint8_t for_each_call_length(uint8_t op) {
    switch (op) {
        case OP_CALL_THIS1: return OP_LEN_CALL_THIS1;
        case OP_CALL_THIS2: return OP_LEN_CALL_THIS2;
        case OP_CALL_PROP1: return OP_LEN_CALL_PROP1;
        case OP_CALL_PROP2: return OP_LEN_CALL_PROP2;
        case OP_CALL_PROP1_8: return OP_LEN_CALL_PROP1_8;
        case OP_CALL_PROP2_8: return OP_LEN_CALL_PROP2_8;
        case OP_CALL: return OP_LEN_CALL;
        default: return 0;
    }
}

static inline int try_for_each_frame(VmState *vm, const uint8_t *post, uint8_t dst,
    uint64_t callee, uint64_t array, const uint64_t *args, uint32_t argc) {
#ifdef IBEX_JIT
    if (vm->jit_fns) return 0;
#endif
    const uint8_t *ip = vm->cur_ip;
    uint8_t len = for_each_call_length(*ip);
    if (!len || ip + len != post || ip[1] != dst || !args || argc < 1 || argc > 2) return 0;
    return ibex_begin_for_each(vm, callee, array, args[0], argc == 2 ? args[1] : ETAG_UNDEFINED, len);
}
#endif
