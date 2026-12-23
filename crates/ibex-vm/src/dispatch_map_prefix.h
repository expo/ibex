/* @ref LLP 0037.000#47 — keep an unobservable keys iterator virtual from the
 * first call through the normal IteratorClose. Retry only the unmatched edge. */
#ifdef IBEX_AOT_CENSUS
extern void ibex_census_map_prefix(VmState *, uint32_t);
#endif

static inline int prefix_builtin(const VmState *vm, const Pic4 *ic, uint32_t shape,
                                 uint32_t proto, uint32_t bid) {
    const PicEntry *e = ic->entries;
    if (!proto || e->shape_id != shape || e->aux_u32 != proto ||
        e->kind_epoch != ((vm->proto_epoch << 8) | PIC_PROTO_INLINE)) return 0;
    const uint8_t *p = vm->cage_base + proto;
    if (*p != CELL_OBJECT || e->slot >= (rd_u32(p) >> 16)) return 0;
    uint32_t fn = rd_u32(p + OFF_OBJ_SLOTS + e->slot * 4u);
    return fn && (fn & STAG_MASK) == STAG_OBJECT && vm->cage_base[fn] == CELL_NATIVE_FN &&
           !(rd_u32(vm->cage_base + fn) & FLAG_NF_BOUND_PTR) &&
           !rd_u32(vm->cage_base + fn + OFF_NF_BOUND_CAP) &&
           rd_u32(vm->cage_base + fn + OFF_HDR_EXTRA) == bid;
}

static inline int prefix_bytes(VmState *vm, uint64_t v, const uint8_t **data, uint32_t *len) {
    if ((v & PTAG_MASK) != PTAG_STRING) return 0;
    const uint8_t *s = vm->cage_base + (uint32_t)v;
    uint32_t meta = rd_u32(s), bytes;
    return !(meta & FLAG_TWO_BYTE) &&
           str_raw_view(vm, vm->cage_base, s, meta, data, len, &bytes);
}

/* @ref LLP 0037.000#117 — a private edge changes neither guest
 * register until both the entire prefix and its charge have been proved. */
IBEX_ALWAYS_INLINE uint32_t prefix_step(
    uint8_t *cage, uint32_t proto, const uint8_t *key, uint32_t len,
    uint32_t *node, uint32_t *index, uint32_t budget
) {
    uint32_t pos = *index;
    const uint8_t *map = cage + *node;
    if (rd_u32(map + OFF_COLL_PROPS) || rd_u32(map + OFF_COLL_PROTO) != proto) return 0;
    uint32_t entries = rd_u32(map + OFF_COLL_ENTRIES);
    if (!entries || cage[entries] != CELL_SV_ARRAY) return 0;
    const uint8_t *cell = cage + entries;
    uint32_t n = rd_u32(cell + OFF_SVA_LEN);
    if (n > rd_u32(cell + OFF_HDR_EXTRA) || n > 512u || (n & 1u)) return 0;

    /* Each rejected live key takes one backedge. A full match of m bytes
     * takes m - 1 character backedges. Keep the last refill tick in the VM. */
    uint32_t rejects = 0, holes = 0;
    for (uint32_t j = 0; j < n; j += 2u) {
        const uint8_t *slot = cell + OFF_SVA_SLOTS + 4u * j;
        uint32_t elem = rd_u32(slot);
        /* @ref LLP 0031.017#deleted-entries — leave a metered step to the VM. */
        if (elem == SV_EMPTY) {
            if (++holes >= 64u) return 0;
            continue;
        }
        holes = 0;
        if ((elem & STAG_MASK) != STAG_STRING) return 0;
        const uint8_t *str = cage + (elem & ~STAG_MASK);
        if ((rd_u32(str) & (FLAG_TWO_BYTE | 255u)) != CELL_STRING_INLINE) return 0;
        uint32_t m = rd_u32(str + OFF_HDR_EXTRA);
        uint32_t avail = rd_u32(str + OFF_STR_INLINE_BYTE_LEN);
        if (m > avail || avail > INT32_MAX) return 0;
        const uint8_t *s = str + OFF_STR_INLINE_DATA;
        if (!m || s[0] != key[pos]) {
            if (++rejects >= budget) return 0;
            continue;
        }
        if (m > len - pos || m > 256u || rejects + m > budget || memcmp(s, key + pos, m)) return 0;
        /* No intervening mutation. Map.get of this very key is the next slot. */
        uint32_t child = rd_u32(slot + 4);
        if (!child || (child & STAG_MASK) != STAG_OBJECT || cage[child] != CELL_MAP) return 0;
        *node = child;
        *index = pos + m;
        return rejects + m;
    }
    return 0;
}

/* Zero means miss. Otherwise return the fuel charge plus one, including
 * the zero-cost case of a matching single byte in the first live entry. */
/* @ref LLP 0037.000#183 — inline only at the linked C11 entry. */
#ifdef IBEX_LINK_OPERANDS
IBEX_ALWAYS_INLINE
#else
static __attribute__((noinline))
#endif
uint32_t ibex_map_prefix(
    VmState *vm, const struct AotEditRow *r, uint64_t *regs, const Pic4 *ics, uint32_t budget
) {
    if (vm->gc_stress || !vm->iter_obj_shape || !vm->proto_epoch ||
        vm->iter_proto_clean_epoch != vm->proto_epoch ||
        vm->nursery_end < vm->nursery_ptr || vm->nursery_end - vm->nursery_ptr < 32u) return 0;
    uint8_t *cage = vm->cage_base;
    uint64_t node = regs[r->column];
    if ((node & PTAG_MASK) != PTAG_OBJECT || (uint32_t)node < 65536u) return 0;
    const uint8_t *map = cage + (uint32_t)node;
    if (*map != CELL_MAP) return 0;
    /* The clean epoch covers Symbol.iterator and the absence of return.
     * next, keys, get and Math.min are independently rebindable data slots. */
    if (!prefix_builtin(vm, ics + r->current, SYNTH_SHAPE_MAP, vm->map_proto, BID_MAP_KEYS) ||
        !prefix_builtin(vm, ics + r->query, vm->iter_obj_shape, vm->iter_protos[1], BID_ITERATOR_NEXT) ||
        !prefix_builtin(vm, ics + r->method_ic, SYNTH_SHAPE_MAP, vm->map_proto, BID_MAP_GET) ||
        !ibex_cached_math_min(vm, cage, ics + r->letter, ics + r->global_ic)) return 0;

    const uint8_t *key, *sentinel;
    uint32_t len, zero;
    uint64_t index = regs[r->matrix];
    if (!prefix_bytes(vm, regs[r->limit], &key, &len) ||
        !prefix_bytes(vm, regs[r->previous], &sentinel, &zero) || zero ||
        regs[r->minimum] != f64_to_u64(len) || index >= FIRST_TAG_BITS) return 0;
    double d = u64_to_f64(index);
    if (!(d >= 0 && d < len) || (double)(uint32_t)d != d) return 0;
    uint32_t pos = (uint32_t)d;
    /* The first match costs charge-1. Each further match also
     * traverses the outer backedge. On a miss leave that backedge and
     * the entire unmatched component to the original bytecode. */
    uint32_t current = (uint32_t)node, spent = 0;
    do {
#ifdef IBEX_AOT_CENSUS
        uint32_t before = pos;
#endif
        uint32_t charge = prefix_step(cage, vm->map_proto, key, len, &current, &pos, budget - spent);
        if (!charge) break;
        spent += charge;
#ifdef IBEX_AOT_CENSUS
        ibex_census_map_prefix(vm, pos - before);
#endif
    } while (r->reserved[1] == 5u && pos < len && spent < budget);
    if (spent) {
        regs[r->column] = PTAG_OBJECT | current;
        regs[r->matrix] = f64_to_u64(pos);
    }
    return spent;
}

#define IBEX_TRY_MAP_PREFIX() do { \
    if (__builtin_expect(vm->aot_edit_rows != NULL, 0)) { \
        const struct AotEditRow *r_ = &vm->aot_edit_rows[fp->fn_id]; \
        if (r_->pc != UINT32_MAX && (r_->reserved[1] == 2u || r_->reserved[1] == 5u) && \
            vm->funcs[fp->fn_id].code + r_->pc == ip) { \
            uint32_t result_ = ibex_map_prefix(vm, r_, regs, ics, budget); \
            if (result_) { \
                budget -= result_ - 1u; \
                NEXT_AT(ip + r_->reserved[0]); \
            } \
        } \
    } \
} while (0)
