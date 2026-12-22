#ifndef IBEX_AOT_TRAVERSAL_DECISION
#define IBEX_AOT_TRAVERSAL_DECISION
/* @ref LLP 0037.000#105 — the cache expires with this pure attempt. */
typedef struct {
    uint64_t first, second, answer, visitor;
    uint32_t ticks, branch;
} WlDecision;
enum { WL_TEXT, WL_EMPTY_TEXT, WL_PLAIN_ARRAY, WL_CLASSES };

static inline uint32_t wl_discriminate(const VmState *vm, uint64_t v) {
    if (WL_TAG(v, PTAG_STRING))
        return rd_u32(vm->cage_base + (uint32_t)v + OFF_HDR_EXTRA) ? WL_TEXT : WL_EMPTY_TEXT;
    if (!WL_TAG(v, PTAG_OBJECT)) return WL_CLASSES;
    const uint8_t *obj = vm->cage_base + (uint32_t)v;
    if (*obj == CELL_ARRAY && !rd_u32(obj + OFF_ARR_PROPS) &&
        rd_u32(obj + OFF_ARR_PROTO) == vm->array_proto &&
        !(rd_u32(obj) & FLAG_ARRAY_HAS_INDEX_PROPS)) return WL_PLAIN_ARRAY;
    return WL_CLASSES;
}
#endif
