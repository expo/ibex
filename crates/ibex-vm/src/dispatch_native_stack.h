#ifndef IBEX_DISPATCH_NATIVE_STACK_H
#define IBEX_DISPATCH_NATIVE_STACK_H

/* @ref LLP 0019.003#35-large-argument-lists — refuse to nest a callback here, so that the
 * checked entry in Rust throws. An address on any other stack is never in the reserve. */
static inline int ibex_native_stack_low(const VmState *vm) {
    uintptr_t sp;
#if defined(__x86_64__)
    __asm__("mov %%rsp, %0" : "=r"(sp));
#elif defined(__aarch64__)
    __asm__("mov %0, sp" : "=r"(sp));
#else
    sp = (uintptr_t)__builtin_frame_address(0);
#endif
    return sp - vm->native_low < vm->native_reserve;
}

#endif
