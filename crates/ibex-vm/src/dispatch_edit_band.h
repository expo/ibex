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

/* The tag-4 binder proves these operand positions and branches. Both
 * ordinary iterator steps and runs of rejected rows need the same guards. */
struct BandStep {
    const uint8_t *op, *copy;
    uint64_t iter, next;
    uint32_t start;
    uint8_t cleanup;
};

/* @ref LLP 0037.000#183 — keep the verified operands constant in a linked window. */
#ifdef IBEX_LINK_OPERANDS
IBEX_ALWAYS_INLINE
#else
static inline
#endif
int band_step(VmState *vm, const uint8_t *ip, const uint8_t *resume,
              const uint64_t *regs, struct BandStep *step) {
    const uint8_t *reject = resume + OP_LEN_GT + OP_LEN_JFALSE8;
    const uint8_t *check = reject + (int8_t)reject[1];
    const uint8_t *jump = check + OP_LEN_JTRUE;
    const uint8_t *arm = jump + rd_i16(jump + 1);
    step->op = arm + OP_LEN_LOAD_TRUE;
    step->cleanup = arm[1];
    const uint8_t *skip = step->op + OP_LEN_ITER_NEXT + OP_LEN_LOAD_FALSE;
    step->copy = skip + (int8_t)skip[1];
    const uint8_t *cmp = step->copy + OP_LEN_MOV;
    const uint8_t *base = ip - OP_LEN_MOV - OP_LEN_LOAD_ZERO - OP_LEN_GET_LENGTH;
    step->iter = regs[step->op[2]];
    step->next = regs[step->op[3]];
    const uint8_t *unused;
    uint32_t sentinel;
    return regs[check[1]] == ETAG_FALSE && band_keys(vm, step->iter, step->next) &&
           prefix_bytes(vm, regs[cmp[2]], &unused, &sentinel) && !sentinel &&
           band_integer(regs[base[2]], 32768u, &step->start) && step->start;
}

#if defined(IBEX_BAND_REJECTIONS) && !defined(IBEX_AOT_CENSUS)
/* @ref LLP 0037.000#96 — commit only a prefix whose last key is
 * guaranteed to overwrite the entire previous row before any exit. */
IBEX_ALWAYS_INLINE unsigned band_rejected(VmState *vm, const uint8_t *data,
        uint32_t row, uint32_t width, uint32_t first, uint32_t end,
        uint32_t distance, const uint8_t *query, uint64_t iter,
        uint64_t *value, const uint8_t **key, uint32_t *length,
        uint32_t budget, uint32_t remaining, unsigned rows) {
    uint32_t count = end - first;
    if (rows >= 63 || remaining < 2 * count || budget <= 2 * count + 1 ||
        data[row + first] < distance) return 0;

    /* A deletion or insertion costs at least d + 1. Only a matching
     * diagonal at d can tie the limit. Hash collisions decline a skip.
     * Exclude 255 on the diagonal so no stored cost wraps to zero. */
    const uint8_t *above = data + row - width;
    if (above[end] < distance) return 0;
    uint64_t risk = 0;
    for (uint32_t j = first; j < end; ++j) {
        if (above[j] < distance || above[j] == 255) return 0;
        if (above[j] == distance) risk |= UINT64_C(1) << (query[j] & 63u);
    }
    if ((risk >> (**key & 63u)) & 1u) return 0;

    /* @ref LLP 0031.017#deleted-entries — stop before the first hole.
     * A cleared or forwarded entries array needs the ordinary step. */
    uint8_t *cage = vm->cage_base, *slots = cage + (uint32_t)iter + OFF_OBJ_SLOTS;
    uint32_t target = rd_u32(slots), index = rd_u32(slots + 4);
    if (!target || (target & STAG_MASK) != STAG_OBJECT || cage[target] != CELL_MAP ||
        (index & STAG_MASK) != STAG_SMI || (int32_t)index < 0) return 0;
    uint32_t off = rd_u32(cage + target + OFF_COLL_ENTRIES);
    if (!off || rd_u32(slots + 12) != (off | STAG_CELL) || cage[off] != CELL_SV_ARRAY) return 0;
    const uint8_t *entries = cage + off;
    uint32_t n = rd_u32(entries + OFF_SVA_LEN);
    if (n > rd_u32(entries + OFF_HDR_EXTRA)) return 0;
    uint32_t at = index >> 3, skipped = 0;
    do {
        if (at >= (n >> 1) || at >= 0x0fffffffu) break;
        uint32_t raw = rd_u32(entries + OFF_SVA_SLOTS + (size_t)at * 8u);
        if ((raw & STAG_MASK) != STAG_STRING) break;
        uint64_t text = PTAG_STRING | (raw & ~STAG_MASK);
        const uint8_t *bytes;
        uint32_t size;
        if (!prefix_bytes(vm, text, &bytes, &size) || !size ||
            bytes[0] >= 128 || !vm->ascii_chars[bytes[0]] ||
            band_alias(data + row + 1, end, bytes, size)) break;
#if IBEX_BAND_REJECTIONS == 2
        /* Replay only the skipped row on a private copy. The two rows
         * together occupy at most 512 bytes and row + end was checked. */
        uint8_t copy[512];
        memcpy(copy, above, width + end + 1u);
        if (ibex_edit_columns(copy, width, 0, query, **key, first, count,
                              copy[width]) <= distance) __builtin_trap();
#endif
        *value = text;
        *key = bytes;
        *length = size;
        ++skipped;
        ++at;
        budget -= count + 1;
        remaining -= count;
        ++rows;
    } while (rows < 63 && remaining >= 2 * count && budget > 2 * count + 1 &&
             !((risk >> (**key & 63u)) & 1u));
    if (skipped) {
        index = (at << 3) | STAG_SMI;
        memcpy(slots + 4, &index, 4);
#if defined(IBEX_JIT) || defined(__aarch64__)
        vm->map_key_slot = (at - 1) * 2u;
#endif
    }
    return skipped;
}
#endif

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

#if defined(IBEX_BAND_REJECTIONS) && !defined(IBEX_AOT_CENSUS)
        if (r->reserved[1] == 4u && !pos && !extra && data[row] > distance) {
            struct BandStep step;
            if (band_step(vm, ip, resume, regs, &step) && step.start == i) {
                unsigned dropped = band_rejected(vm, data, row, width, first, end,
                    distance, query, step.iter, &value, &key, &kn, *budget, remaining, rows);
                if (dropped) {
                    *budget -= dropped * (end - first + 1);
                    remaining -= dropped * (end - first);
                    rows += dropped;
                    regs[resume[1]] = ETAG_TRUE;
                    regs[step.op[1]] = value;
                    regs[step.cleanup] = ETAG_FALSE;
                }
            }
        }
#endif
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

        struct BandStep step;
        if (!band_step(vm, ip, resume, regs, &step)) break;
        i = step.start;

        /* The iterator backedge is now committed. On a miss retry IterNext
         * with cleanup armed. On success never consume this key twice. */
        --*budget;
        regs[resume[1]] = ETAG_TRUE;
        regs[step.cleanup] = ETAG_TRUE;
        int result = ibex_dispatch_iter_next(vm, vm->cage_base, step.iter, step.next, &value);
        if (!result) return step.op;
        if (result == 2) return step.op + rd_i16(step.op + 4);
        regs[step.op[1]] = value;
        regs[step.cleanup] = ETAG_FALSE;
        fallback = step.copy;
        if (!prefix_bytes(vm, value, &key, &kn) || !kn) break;
        pos = extra = 0;
    }
    return fallback;
}
