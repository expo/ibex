#ifndef IBEX_LEAF_GETTER_H
#define IBEX_LEAF_GETTER_H
/* @ref LLP 0001#8 — charge the same entry tick as a getter frame.
 * Read only the verified straight-line prefix. Each matched opcode falls through
 * to the next instruction. A hole or an indexed property needs ordinary access. */
#ifdef IBEX_JIT
#define IBEX_GETTER_SOURCE(fm, code) (fm)
static __attribute__((noinline)) int try_leaf_getter(
    uint8_t *cage, uint64_t callee, uint64_t receiver, const FuncExecMeta *fm, uint64_t *value
) {
    const uint8_t *code = fm->code;
#else
/* The inline helper needs only the already verified instruction pointer. */
#define IBEX_GETTER_SOURCE(fm, code) (code)
IBEX_ALWAYS_INLINE int try_leaf_getter(uint8_t *cage, uint64_t callee, uint64_t receiver,
                                      const uint8_t *code, uint64_t *value) {
#endif
    if (code[0] == OP_LOAD_THIS && code[2] == OP_RET && code[3] == code[1]) {
        *value = receiver;
        return 1;
    }
#ifdef IBEX_JIT
    /* @ref LLP 0001#8 — the getter's own cache guards the field.
     * Loading the constant must leave the field register intact. */
    if (code[0] == OP_LOAD_THIS && (code[2] == OP_GET_BY_ID8 || code[2] == OP_GET_BY_ID) && code[4] == code[1]
        && (receiver & PTAG_MASK) == PTAG_OBJECT) {
        const uint8_t *get = code + OP_LEN_LOAD_THIS;
        const uint8_t *next = get + OP_LENGTHS[*get];
        /* Both named reads end with the cache index. */
        const uint8_t *slot = own_inline_slot(cage + (uint32_t)receiver, fm->ics + next[-1]);
        if (!slot) return 0;
        uint32_t sv;
        memcpy(&sv, slot, 4);
        if ((*next != OP_LOAD_ONE && *next != OP_LOAD_I8) || next[1] == get[1]) return 0;
        const uint8_t *op = next + OP_LENGTHS[*next];
        _Static_assert(OP_LEN_ADD == OP_LEN_SUB, "arithmetic width");
        if ((*op != OP_ADD && *op != OP_SUB) || op[2] != get[1] || op[3] != next[1]
            || op[OP_LEN_ADD] != OP_RET || op[OP_LEN_ADD + 1] != op[1]) return 0;
        if ((sv & STAG_MASK) != STAG_SMI && (sv & STAG_MASK) != STAG_BOXED_DOUBLE) return 0;
        double number = u64_to_f64(unpack_sv(cage, sv));
        double delta = *next == OP_LOAD_ONE ? 1.0 : (double)(int8_t)next[2];
        *value = f64_to_u64(*op == OP_ADD ? number + delta : number - delta);
        return 1;
    }
#endif
    if (code[0] != OP_GET_UPVAL || code[3] != OP_GET_BY_IDX || code[1] != code[5]
        || code[7] != OP_RET || code[4] != code[8]) return 0;
    uint32_t capture;
    memcpy(&capture, cage + (uint32_t)callee + OFF_CL_UPVALS + (size_t)code[2] * 4u, 4);
    if ((capture & STAG_MASK) != STAG_OBJECT) return 0;
    const uint8_t *arr = cage + (capture & ~7u);
    uint64_t hdr;
    memcpy(&hdr, arr, sizeof(hdr));
    uint32_t meta = (uint32_t)hdr, index = code[6];
    if ((meta & (0xffu | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY
        || (meta >> 16) != 1u || index >= (uint32_t)(hdr >> 32)) return 0;
    uint32_t storage;
    memcpy(&storage, arr + OFF_ARR_STORAGE, sizeof(storage));
    if (storage == 0u) return 0;
    const uint8_t *data = cage + storage;
    uint32_t used;
    memcpy(&used, data + OFF_SVA_LEN, sizeof(used));
    if (index >= used) return 0;
    uint32_t sv;
    memcpy(&sv, data + OFF_SVA_SLOTS + (size_t)index * 4u, sizeof(sv));
    if (sv == SV_EMPTY) return 0;
    *value = unpack_sv(cage, sv);
    return 1;
}
#endif
