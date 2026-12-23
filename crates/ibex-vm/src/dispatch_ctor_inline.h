#ifndef IBEX_DISPATCH_CTOR_INLINE_H
#define IBEX_DISPATCH_CTOR_INLINE_H

/* @ref LLP 0001#8 — true leaves a prepared, unpaid frame in fp[1].
 * Otherwise the call is complete and the result is in out. */
extern int32_t ibex_slow_begin_construct(VmState *vm, uint64_t callee, const uint64_t *args,
    uint32_t argc, uint8_t dst, uint64_t *out) IBEX_COLD;

/* Copy up to 16 arguments out of a spread array and return their count, or -1. */
IBEX_ALWAYS_INLINE int unpack_call_array(const uint8_t *cage, uint64_t arr_v, uint64_t arg_buf[16]) {
    const uint8_t *arr = cage + (uint32_t)arr_v;
    uint64_t ahdr; memcpy(&ahdr, arr, 8);
    uint32_t ameta = (uint32_t)ahdr, alen = (uint32_t)(ahdr >> 32);
    if (__builtin_expect((ameta & 0xffu) != CELL_ARRAY || alen > 16u, 0)) return -1;
    if (alen > 0u) {
        uint32_t st_off; memcpy(&st_off, arr + 12, 4);
        if (__builtin_expect(st_off == 0u, 0)) return -1;
        const uint8_t *st = cage + st_off;
        uint32_t st_len; memcpy(&st_len, st + 8, 4);
        if (__builtin_expect(alen > st_len, 0)) return -1;
        uint32_t ek = ameta >> 16;
        if (ek == 0u) {
            for (uint32_t i = 0u; i < alen; i++) {
                double dv; memcpy(&dv, st + 16 + (size_t)i * 8u, 8);
                arg_buf[i] = f64_to_u64(dv);
            }
        } else if (ek == 1u) {
            for (uint32_t i = 0u; i < alen; i++) {
                uint32_t sv; memcpy(&sv, st + 16 + (size_t)i * 4u, 4);
                arg_buf[i] = unpack_sv(cage, sv);
            }
        } else {
            return -1;
        }
    }
    return (int)alen;
}

/* Unrolled fill of `icap` (even, 2..=32) inline object slots with `SV_EMPTY`. */
IBEX_ALWAYS_INLINE void init_empty_obj_slots(uint8_t *inst, uint32_t icap) {
    uint64_t emp2 = (uint64_t)SV_EMPTY | ((uint64_t)SV_EMPTY << 32);
    switch (icap >> 1) {
        case 16: memcpy(inst + 136, &emp2, 8); IBEX_FALLTHROUGH;
        case 15: memcpy(inst + 128, &emp2, 8); IBEX_FALLTHROUGH;
        case 14: memcpy(inst + 120, &emp2, 8); IBEX_FALLTHROUGH;
        case 13: memcpy(inst + 112, &emp2, 8); IBEX_FALLTHROUGH;
        case 12: memcpy(inst + 104, &emp2, 8); IBEX_FALLTHROUGH;
        case 11: memcpy(inst + 96, &emp2, 8); IBEX_FALLTHROUGH;
        case 10: memcpy(inst + 88, &emp2, 8); IBEX_FALLTHROUGH;
        case 9: memcpy(inst + 80, &emp2, 8); IBEX_FALLTHROUGH;
        case 8: memcpy(inst + 72, &emp2, 8); IBEX_FALLTHROUGH;
        case 7: memcpy(inst + 64, &emp2, 8); IBEX_FALLTHROUGH;
        case 6: memcpy(inst + 56, &emp2, 8); IBEX_FALLTHROUGH;
        case 5: memcpy(inst + 48, &emp2, 8); IBEX_FALLTHROUGH;
        case 4: memcpy(inst + 40, &emp2, 8); IBEX_FALLTHROUGH;
        case 3: memcpy(inst + 32, &emp2, 8); IBEX_FALLTHROUGH;
        case 2: memcpy(inst + 24, &emp2, 8); IBEX_FALLTHROUGH;
        case 1: memcpy(inst + 16, &emp2, 8); IBEX_FALLTHROUGH;
        default: break;
    }
}

/* Nursery ObjectCell allocation for Construct fast paths (checks all 4 ctor_proto_shapes). */
IBEX_ALWAYS_INLINE int inline_alloc_ctor_inst(VmState *vm, uint8_t *cage, uint32_t ish, uint32_t cpr, uint32_t icap, uint64_t *out_inst) {
    if (icap == 0u || icap > 32u || (icap & 1u) != 0u) icap = 12u;
    uint32_t size = 16u + icap * 4u;
    if (__builtin_expect(vm->gc_stress || vm->nursery_ptr > vm->nursery_end || size > vm->nursery_end - vm->nursery_ptr, 0)) return 0;
    const uint8_t *pr = cage + cpr; uint64_t phdr; memcpy(&phdr, pr, 8);
    uint32_t pm = (uint32_t)phdr, psh = (uint32_t)(phdr >> 32), psl = 0xffffffffu;
    if (psh != 0u) {
        if (vm->ctor_proto_shapes[0] == psh) psl = vm->ctor_proto_slots[0];
        else if (vm->ctor_proto_shapes[1] == psh) psl = vm->ctor_proto_slots[1];
        else if (vm->ctor_proto_shapes[2] == psh) psl = vm->ctor_proto_slots[2];
        else if (vm->ctor_proto_shapes[3] == psh) psl = vm->ctor_proto_slots[3];
    }
    if (__builtin_expect(psl >= (pm >> 16), 0)) return 0;
    uint32_t psv; memcpy(&psv, pr + 16u + (size_t)psl * 4u, 4); uint64_t pv = unpack_sv(cage, psv);
    if (__builtin_expect((pv & PTAG_MASK) != PTAG_OBJECT || cage[(uint32_t)pv] != CELL_OBJECT, 0)) return 0;
    uint32_t off = vm->nursery_ptr; vm->nursery_ptr += size;
    uint8_t *inst = cage + off;
    uint64_t iw0 = (uint64_t)(CELL_OBJECT | (icap << 16)) | ((uint64_t)ish << 32);
    uint64_t iw1 = ((uint64_t)(uint32_t)pv) << 32;
    memcpy(inst, &iw0, 8); memcpy(inst + 8u, &iw1, 8);
    init_empty_obj_slots(inst, icap);
    *out_inst = PTAG_OBJECT | (uint64_t)off;
    return 1;
}

#endif
