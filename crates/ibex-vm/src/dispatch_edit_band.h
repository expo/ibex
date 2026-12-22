/* @ref LLP 0037.000#94 — start a complete row at the outer comparison.
 * The original inner header still handles short grants and resumed rows. */
static inline int band_integer(uint64_t v, uint32_t max, uint32_t *out) {
    if (v >= FIRST_TAG_BITS) return 0;
    double d = u64_to_f64(v);
    if (!(d >= 0 && d <= max) || (double)(uint32_t)d != d) return 0;
    *out = (uint32_t)d;
    return 1;
}

static inline int band_alias(const uint8_t *a, uint32_t n, const uint8_t *b, uint32_t m) {
    uintptr_t x = (uintptr_t)a, y = (uintptr_t)b;
    return x < y ? y - x < n : x - y < m;
}

/* @ref LLP 0037.000#96 — use only the nonallocating Map.keys case.
 * The iterator is real. Its captured next method, cursor and forwarding
 * state are the same ones used by the ordinary IterNext handler. */
static inline int band_keys(VmState *vm, uint64_t iter, uint64_t next) {
    if (!vm->iter_obj_shape || (iter & PTAG_MASK) != PTAG_OBJECT ||
        (next & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *it = vm->cage_base + (uint32_t)iter;
    const uint8_t *fn = vm->cage_base + (uint32_t)next;
    return *it == CELL_OBJECT && rd_u32(it + OFF_HDR_EXTRA) == vm->iter_obj_shape &&
           (rd_u32(it) >> 16) >= 4u && rd_u32(it + OFF_OBJ_SLOTS + 8) == ((4u << 3) | STAG_SMI) &&
           *fn == CELL_NATIVE_FN && rd_u32(fn + OFF_HDR_EXTRA) == BID_ITERATOR_NEXT &&
           !(rd_u32(fn) & FLAG_NF_BOUND_PTR) && !rd_u32(fn + OFF_NF_BOUND_CAP);
}

/* @ref LLP 0037.000#183 — inline only at the linked C11 entry. */
#ifdef IBEX_LINK_OPERANDS
IBEX_ALWAYS_INLINE
#else
static __attribute__((noinline))
#endif
const uint8_t *ibex_edit_band(
    VmState *vm, const struct AotEditRow *r, const uint8_t *ip, uint64_t *regs,
    const Pic4 *ics, uint32_t *budget
) {
    /* The binder checks the two short forward targets and all operand
     * positions. Read the actual GetByVal, Mul and exit Gt operands. */
    const uint8_t *read = ip + ip[3], *mul = read + OP_LEN_GET_BY_VAL;
    const uint8_t *skip = ip + r->reserved[0] + OP_LEN_JLESS8;
    const uint8_t *resume = skip + skip[1];
    const Pic4 *last = ics + r->global_ic;
    uint32_t pos, i, width, distance;
    if (vm->gc_stress || *budget <= 1u ||
        !band_integer(regs[ip[1]], 32768u, &pos) ||
        !band_integer(regs[mul[2]], 256u, &width) || width < 2 ||
        !band_integer(regs[mul[3]], 32768u, &i) || !i ||
        !band_integer(regs[resume[3]], 256u, &distance) ||
        !ibex_edit_math(vm, vm->cage_base, last - 4, last - 3, BID_MATH_MAX) ||
        !ibex_cached_math_min(vm, vm->cage_base, last - 2, last - 1) ||
        !ibex_cached_math_min(vm, vm->cage_base, last, last + 1)) return NULL;
    const uint8_t *query, *key;
    uint32_t qn, kn;
    if (!prefix_bytes(vm, regs[r->query], &query, &qn) || width - 1u != qn ||
        !prefix_bytes(vm, regs[read[2]], &key, &kn) || pos >= kn) return NULL;
    uint32_t length;
    uint8_t *data = ibex_edit_matrix(vm, vm->cage_base, regs[r->matrix], &length);
    if (!data || regs[ip[1]] != f64_to_u64(pos)) return NULL;

    /* @ref LLP 0037.000#96 — every committed row can resume at Gt. Charge
     * the position backedge only if its following row can also commit.
     * On a rejection a real iterator step has its own recovery points. */
    uint64_t value = regs[read[2]];
    const uint8_t *fallback = NULL;
    uint32_t extra = 0, remaining = 256;
    for (unsigned rows = 0; rows < 64; ++rows) {
        uint32_t first = i > distance + 1u ? i - distance - 1u : 0u;
        uint32_t end = i + distance < qn ? i + distance : qn;
        uint32_t row = i * width;
        if (first >= end || end - first > remaining || end - first + extra >= *budget ||
            row + end >= length || key[pos] >= 128u || !vm->ascii_chars[key[pos]] ||
            band_alias(data + row + 1, end, key, kn) ||
            band_alias(data + row + 1, end, query, qn)) break;

        /* Compare the original cost even if a byte store wraps 256. */
#ifdef IBEX_BAND_COLUMNS
        uint32_t best = IBEX_BAND_COLUMNS(
#else
        double best = ibex_edit_columns(
#endif
            data, row, row - width, query, key[pos], first, end - first, data[row]);
        *budget -= end - first + extra;
        remaining -= end - first;
        regs[r->minimum] = f64_to_u64(best);
#ifdef IBEX_AOT_CENSUS
        ibex_census_edit_row(vm, end - first);
#endif
        if (r->reserved[1] != 4u) return resume;
        regs[read[2]] = value;
        regs[ip[1]] = f64_to_u64(pos);
        regs[mul[3]] = f64_to_u64(i);
        fallback = resume;
        if (*budget <= 2u || !remaining) break;
        if (best <= distance) {
            if (++pos >= kn || ++i > 32768u || pos > 32768u) break;
            extra = 1;
            continue;
        }

        const uint8_t *reject = resume + OP_LEN_GT + OP_LEN_JFALSE8;
        const uint8_t *check = reject + (int8_t)reject[1];
        const uint8_t *jump = check + OP_LEN_JTRUE;
        const uint8_t *arm = jump + rd_i16(jump + 1);
        const uint8_t *step = arm + OP_LEN_LOAD_TRUE;
        const uint8_t *skip_copy = step + OP_LEN_ITER_NEXT + OP_LEN_LOAD_FALSE;
        const uint8_t *copy = skip_copy + (int8_t)skip_copy[1];
        const uint8_t *cmp = copy + OP_LEN_MOV;
        const uint8_t *base = ip - OP_LEN_MOV - OP_LEN_LOAD_ZERO - OP_LEN_GET_LENGTH;
        uint64_t iter = regs[step[2]], next = regs[step[3]];
        const uint8_t *unused;
        uint32_t sentinel;
        if (regs[check[1]] != ETAG_FALSE || !band_keys(vm, iter, next) ||
            !prefix_bytes(vm, regs[cmp[2]], &unused, &sentinel) || sentinel ||
            !band_integer(regs[base[2]], 32768u, &i) || !i) break;

        /* The iterator backedge is now committed. On a miss retry IterNext
         * with cleanup armed. On success never consume this key twice. */
        --*budget;
        regs[resume[1]] = ETAG_TRUE;
        regs[arm[1]] = ETAG_TRUE;
        int result = ibex_dispatch_iter_next(vm, vm->cage_base, iter, next, &value);
        if (!result) return step;
        if (result == 2) return step + rd_i16(step + 4);
        regs[step[1]] = value;
        regs[arm[1]] = ETAG_FALSE;
        fallback = copy;
        if (!prefix_bytes(vm, value, &key, &kn) || !kn) break;
        pos = extra = 0;
    }
    return fallback;
}
