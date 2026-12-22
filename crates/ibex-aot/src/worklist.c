#ifndef IBEX_AOT_WORKLIST
#define IBEX_AOT_WORKLIST
/* @ref LLP 0037.000#48 — pure worklist guards. No helper here enters guest code. */
#define WL_TAG(v,t) (((v) & PTAG_MASK) == (t))
#define WL_REQUIRE(x) do { if (__builtin_expect(!(x), 0)) return 0; } while (0)
static inline int wl_closure(VmState *vm, uint64_t fn, uint32_t id, IbexAotFn expected) {
    WL_REQUIRE(WL_TAG(fn, PTAG_OBJECT));
    const uint8_t *cl = vm->cage_base + (uint32_t)fn;
    return *cl == CELL_CLOSURE && rd_u32(cl + OFF_HDR_EXTRA) == id &&
        rd_u32(cl + OFF_CL_MOD_ID) == vm->cur_module_id &&
        vm->funcs[id].aot_fn == expected && vm->funcs[id].code != NULL;
}

static inline int wl_builtin(const uint8_t *cage, uint64_t fn, uint32_t id) {
    WL_REQUIRE(WL_TAG(fn, PTAG_OBJECT));
    const uint8_t *o = cage + (uint32_t)fn;
    return *o == CELL_NATIVE_FN && !(rd_u32(o) & FLAG_NF_BOUND_PTR) && rd_u32(o + OFF_HDR_EXTRA) == id && !rd_u32(o + OFF_NF_BOUND_CAP);
}

static inline int wl_array_method(VmState *vm, const Pic4 *ic, uint32_t id, uint64_t *method) {
    return inline_pic_get_proto_synth(vm, vm->cage_base, SYNTH_SHAPE_ARRAY, ic, method) &&
        wl_builtin(vm->cage_base, *method, id);
}

static inline int wl_index(const uint8_t *cage, uint64_t arr, uint32_t i, uint64_t *out) {
    WL_REQUIRE(WL_TAG(arr, PTAG_OBJECT));
    const uint8_t *o = cage + (uint32_t)arr;
    uint32_t meta = rd_u32(o), st = rd_u32(o + OFF_ARR_STORAGE);
    WL_REQUIRE((meta & (0xffu | FLAG_ARRAY_HAS_INDEX_PROPS)) == CELL_ARRAY &&
        (meta >> 16) == 1 && i < rd_u32(o + OFF_HDR_EXTRA) && st);
    const uint8_t *s = cage + st;
    WL_REQUIRE(i < rd_u32(s + OFF_SVA_LEN) && i < rd_u32(s + OFF_HDR_EXTRA));
    uint32_t sv = rd_u32(s + OFF_SVA_SLOTS + i * 4u);
    WL_REQUIRE(sv != SV_EMPTY);
    *out = unpack_sv(cage, sv);
    return 1;
}

static inline int wl_global(VmState *vm, const Pic4 *ic, uint64_t *out) {
    const uint8_t *o = vm->cage_base + vm->global_obj;
    const PicEntry *e = ic->entries;
    uint32_t cap = rd_u32(o) >> 16;
    return e->shape_id && e->shape_id == rd_u32(o + OFF_HDR_EXTRA) &&
        (e->kind_epoch & 255u) == PIC_OWN_INLINE && e->slot < cap &&
        inline_read_own_slot(vm->cage_base, o, cap, e->slot, out);
}

/* A hit proves membership without inspecting arbitrary keys or changing insertion order. */
static inline int wl_has(VmState *vm, uint64_t v, uint64_t key) {
    WL_REQUIRE(WL_TAG(v, PTAG_OBJECT) && WL_TAG(key, PTAG_STRING));
    const uint8_t *o = vm->cage_base + (uint32_t)v;
    WL_REQUIRE(*o == CELL_SET && !(rd_u32(o) >> 16) && rd_u32(o + OFF_HDR_EXTRA));
    uint32_t epoch = rd_u32(o + OFF_COLL_PAD), entries = rd_u32(o + OFF_COLL_ENTRIES);
    WL_REQUIRE((!epoch || epoch == vm->obj_hash_epoch) && entries);
    const uint8_t *p = vm->cage_base + entries;
    uint32_t n = rd_u32(p + OFF_SVA_LEN);
    WL_REQUIRE(n <= 32u && n <= rd_u32(p + OFF_HDR_EXTRA));
    for (uint32_t i = 0; i < n; ++i)
        if (rd_u32(p + OFF_SVA_SLOTS + i * 4u) == ((uint32_t)key | STAG_STRING)) return 1;
    return 0;
}

/* @ref LLP 0037.000#51 — speculate only on short primitive strings.
 * If the suffix has any consumer, the real concatenations run on replay. */
static inline int wl_defer(const uint8_t *cage, uint64_t base, uint64_t right, uint32_t *pending) {
    WL_REQUIRE(WL_TAG(base, PTAG_STRING) && WL_TAG(right, PTAG_STRING));
    uint32_t n = rd_u32(cage + (uint32_t)base + OFF_HDR_EXTRA);
    uint32_t m = rd_u32(cage + (uint32_t)right + OFF_HDR_EXTRA);
    WL_REQUIRE(n <= 65536 && m <= 65536 && *pending + n + m <= 65536);
    *pending += m;
    return 1;
}

/* The read-only no-match case of native_regexp. Limit the proof to a
 * bounded one-byte input and an ASCII mask. Do not alter lastIndex or
 * cross the finite-fuel matcher, even when the answer is predictable. */
static inline int wl_char_test(VmState *vm, uint64_t recv, uint64_t arg, uint64_t *out, uint32_t *left) {
    WL_REQUIRE(WL_TAG(recv, PTAG_OBJECT) && WL_TAG(arg, PTAG_STRING) &&
               vm->fuel_remaining_u64 == UINT64_MAX &&
               vm->regexp_replace_valid_epoch == vm->proto_epoch);
    const uint8_t *cage = vm->cage_base, *re = cage + (uint32_t)recv;
    WL_REQUIRE(*re == CELL_REGEXP && rd_u32(re + OFF_RE_PROTO) == vm->regexp_proto &&
               !rd_u32(re + OFF_RE_PROPS) && !(rd_u32(re + OFF_RE_FLAGS) & (1u | 32u)) &&
               (rd_u32(re + OFF_RE_LAST_INDEX) & STAG_MASK) == STAG_SMI);
    uint32_t cid = rd_u32(re + OFF_HDR_EXTRA);
    WL_REQUIRE(cid < vm->num_regexp_fast);
    const RegExpFastEntry *fe = &vm->regexp_fast[cid];
    /* @ref LLP 0037.000#225 — the prefilter alone does not prove a charge. */
    WL_REQUIRE(fe->kind == 1u && fe->flat_replace);
    const uint8_t *str = cage + (uint32_t)arg, *bytes;
    uint32_t meta = rd_u32(str), n, num_bytes;
    WL_REQUIRE(!(meta & FLAG_TWO_BYTE) &&
               str_raw_view(vm, cage, str, meta, &bytes, &n, &num_bytes) && n <= 65536);
    for (uint32_t i = 0; i < n; ++i) {
        uint8_t ch = bytes[i];
        uint64_t mask = ch < 64u ? fe->mask_lo : fe->mask_hi;
        WL_REQUIRE(ch < 128u && !((mask >> (ch & 63u)) & 1u));
    }
    /* Debit only the private budget. A later guard can discard this
     * scan along with all other work since the last checkpoint. */
    uint32_t ticks = n < 32u ? 1u : n / 32u;
    WL_REQUIRE(*left > ticks);
    *left -= ticks;
    *out = ETAG_FALSE;
    return 1;
}

typedef struct { uint64_t receiver; uint16_t atom, id; } WlPredicate;
static inline int wl_predicate(VmState *vm, uint64_t recv, uint64_t arg, uint16_t atom, const Pic4 *ic, WlPredicate *memo, uint64_t *out, uint32_t *left) {
    uint8_t *cage = vm->cage_base;
    WL_REQUIRE(WL_TAG(recv, PTAG_OBJECT));
    if (memo->receiver != recv || memo->atom != atom) {
        uint64_t fn;
        WL_REQUIRE(aot_get_callee(vm, cage, recv, atom, ic, &fn));
        uint16_t bid;
        if (wl_builtin(cage, fn, BID_ARRAY_IS_ARRAY)) bid = BID_ARRAY_IS_ARRAY;
        else if (wl_builtin(cage, fn, BID_SET_HAS)) bid = BID_SET_HAS;
        else if (wl_builtin(cage, fn, BID_REGEXP_TEST)) bid = BID_REGEXP_TEST;
        else return 0;
        *memo = (WlPredicate){recv, atom, bid};
    }
    if (memo->id == BID_ARRAY_IS_ARRAY) return inline_try_array_is_array(vm, cage, arg, out);
    if (memo->id == BID_REGEXP_TEST) return wl_char_test(vm, recv, arg, out, left);
    WL_REQUIRE(memo->id == BID_SET_HAS && wl_has(vm, recv, arg));
    *out = ETAG_TRUE;
    return 1;
}

/* This cache has exactly the lifetime of a single speculative attempt.
 * A resumed loop excludes its real array from every speculative read. */
typedef struct { uint64_t receiver, value, avoid; uint16_t atom; WlPredicate pred[4]; } WlRead;
static inline int wl_read(VmState *vm, WlRead *last, uint64_t recv, uint16_t atom, const Pic4 *ic, uint64_t *out) {
    WL_REQUIRE(WL_TAG(recv, PTAG_OBJECT) || WL_TAG(recv, PTAG_STRING));
    if (last->receiver == recv && last->atom == atom) {
        *out = last->value;
        return 1;
    }
    WL_REQUIRE(ibex_aot_compact_get_by_id(vm, vm->cage_base, recv, atom, ic, out) == 1);
    last->receiver = recv;
    last->value = *out;
    last->atom = atom;
    return 1;
}

static inline int wl_eq(VmState *vm, uint64_t a, uint64_t b) {
    if (a < FIRST_TAG_BITS && b < FIRST_TAG_BITS) return u64_to_f64(a) == u64_to_f64(b);
    if (a == b) return 1;
    if (!WL_TAG(a, PTAG_STRING) || !WL_TAG(b, PTAG_STRING)) return 0;
    uint8_t *cage = vm->cage_base;
    return rd_u32(cage + (uint32_t)a + OFF_HDR_EXTRA) == rd_u32(cage + (uint32_t)b + OFF_HDR_EXTRA) &&
           inline_str_strict_eq(vm, cage, a, b);
}
#endif
