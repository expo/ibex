/* @ref LLP 0024#19-loops-on-unboxed-registers-2026-12-19 — elements and slots in the forms that a typed loop keeps them in. */
typedef struct { uint8_t *data; uint32_t len, kind; } FmArray;

/* @ref LLP 0004#indexed-integer-views — mode 0 reads, 1 may write, FM_OUTPUT only stores.
 * Kinds 0..2 retain the dense array encoding (0 also for Float64Array). The two 32-bit
 * integer views store identical bits, so output views can share one extra kind. */
#define FM_OUTPUT 2
#define FM_WORD 3u
static inline int fm_array(VmState *vm, uint8_t *cage, uint64_t v, int write, FmArray *a) {
    if ((v & PTAG_MASK) != PTAG_OBJECT) return 0;
    uint8_t *o = cage + (uint32_t)v;
    uint32_t m = rd_u32(o), len = rd_u32(o + OFF_HDR_EXTRA), frozen = write ? FLAG_FROZEN : 0u;
    if ((m & (0xffu | FLAG_ARRAY_HAS_INDEX_PROPS | frozen)) == CELL_ARRAY && (m >> 16) <= 2u) {
        uint32_t s = rd_u32(o + OFF_ARR_STORAGE);
        if (!s || rd_u32(o + OFF_ARR_PROPS)) return 0;
        /* DoubleArrayCell and SmallValueArrayCell share len and data offsets (c_abi_parity.rs). */
        uint32_t stored = rd_u32(cage + s + OFF_DA_LEN);
        *a = (FmArray){ cage + s + OFF_DA_ELEMS, stored < len ? stored : len, m >> 16 };
        return 1;
    }
    if ((m & (0xffu | FLAG_TA_AUTO_LEN | frozen)) != CELL_TYPED_ARRAY) return 0;
    uint32_t kind = m >> 16;
    if (kind != 8u && !(write == FM_OUTPUT && (kind == 5u || kind == 6u))) return 0;
    uint32_t buffer = rd_u32(o + OFF_TA_BUFFER), handle = rd_u32(o + OFF_TA_EPT), bytes;
    uint8_t *data;
    if (!buffer || !handle || !ept_resolve_typed_array_rw(vm, o, &data, &bytes) ||
        (rd_u32(cage + buffer) & (0xffu | FLAG_AB_RESIZABLE | FLAG_AB_SHARED)) != CELL_ARRAY_BUFFER ||
        rd_u32(cage + buffer + OFF_AB_EPT) != handle) return 0;
    uint32_t available = bytes >> (kind == 8u ? 3 : 2);
    *a = (FmArray){ data, len < available ? len : available, kind == 8u ? 0u : FM_WORD };
    return 1;
}

/* Open an array in a local whose address is not taken, so it can stay in registers. Length 0 if that fails. */
#define FM_OPEN(v, write, a) ({ FmArray _o = {0}; int _ok = fm_array(vm, cage, v, write, &_o); a = _o; _ok; })

/* A fact that the tests where a copy is entered guarantee. Checked builds trap if it is wrong. */
#ifdef IBEX_AOT_CHECK_FACTS
#define FM_KNOWN(c) do { if (!(c)) __builtin_trap(); } while (0)
#else
#define FM_KNOWN(c) __builtin_assume(c)
#endif

/* An int32 with the same sign of zero. */
IBEX_ALWAYS_INLINE int fm_exact(double d, int64_t *i) {
    int32_t v = js_to_i32(d);
    double back = (double)v;
    uint64_t a, b;
    __builtin_memcpy(&a, &back, 8);
    __builtin_memcpy(&b, &d, 8);
    *i = v;
    return a == b;
}
IBEX_ALWAYS_INLINE int fm_slot_f64(const uint8_t *cage, uint32_t sv, double *d) {
    if (__builtin_expect((sv & STAG_MASK) == STAG_SMI, 1)) { *d = (double)((int32_t)sv >> 3); return 1; }
    if ((sv & STAG_MASK) != STAG_BOXED_DOUBLE) return 0;
    __builtin_memcpy(d, cage + (sv & ~STAG_MASK) + OFF_BD_VALUE, 8);
    return 1;
}
IBEX_ALWAYS_INLINE int fm_slot_int(const uint8_t *cage, uint32_t sv, int64_t *i) {
    double d;
    if (__builtin_expect((sv & STAG_MASK) == STAG_SMI, 1)) { *i = (int32_t)sv >> 3; return 1; }
    return fm_slot_f64(cage, sv, &d) && fm_exact(d, i);
}
IBEX_ALWAYS_INLINE int fm_slot_bits(const uint8_t *cage, uint32_t sv, int64_t *i) {
    double d;
    if (__builtin_expect((sv & STAG_MASK) == STAG_SMI, 1)) { *i = (int32_t)sv >> 3; return 1; }
    if (!fm_slot_f64(cage, sv, &d)) return 0;
    *i = js_to_i32(d);
    return 1;
}
IBEX_ALWAYS_INLINE int fm_slot_box(const uint8_t *cage, uint32_t sv, uint64_t *v) {
    *v = unpack_sv(cage, sv);
    return sv != SV_EMPTY;
}
IBEX_ALWAYS_INLINE double fm_item_f64(const FmArray *a, int64_t k) {
    double d;
    __builtin_memcpy(&d, a->data + k * 8, 8);
    return d;
}
IBEX_ALWAYS_INLINE uint32_t fm_item_slot(const FmArray *a, int64_t k) {
    if (a->kind == FM_WORD) return SV_EMPTY; /* Never decode a raw word as a tagged slot. */
    uint32_t sv;
    __builtin_memcpy(&sv, a->data + k * 4, 4);
    return sv;
}
IBEX_ALWAYS_INLINE int fm_load_f64(const uint8_t *cage, const FmArray *a, int64_t k, double *d) {
    if (a->kind) return fm_slot_f64(cage, fm_item_slot(a, k), d);
    *d = fm_item_f64(a, k);
    return 1;
}
IBEX_ALWAYS_INLINE int fm_load_int(const uint8_t *cage, const FmArray *a, int64_t k, int64_t *i) {
    return a->kind ? fm_slot_int(cage, fm_item_slot(a, k), i) : fm_exact(fm_item_f64(a, k), i);
}
IBEX_ALWAYS_INLINE int fm_load_bits(const uint8_t *cage, const FmArray *a, int64_t k, int64_t *i) {
    if (a->kind) return fm_slot_bits(cage, fm_item_slot(a, k), i);
    *i = js_to_i32(fm_item_f64(a, k));
    return 1;
}
IBEX_ALWAYS_INLINE int fm_load_box(const uint8_t *cage, const FmArray *a, int64_t k, uint64_t *v) {
    if (a->kind) return fm_slot_box(cage, fm_item_slot(a, k), v);
    *v = f64_to_u64(fm_item_f64(a, k));
    return 1;
}
/* Stores that neither allocate nor fill a hole, where an inherited setter could run. */
IBEX_ALWAYS_INLINE int fm_store_word(const FmArray *a, int64_t k, uint32_t raw) {
    __builtin_memcpy(a->data + k * 4, &raw, 4);
    return 1;
}
IBEX_ALWAYS_INLINE int fm_store_int(const FmArray *a, int64_t k, int64_t i) {
    if (a->kind == FM_WORD) return fm_store_word(a, k, (uint32_t)i);
    if (a->kind) {
        if (fm_item_slot(a, k) == SV_EMPTY || i != (int32_t)((uint32_t)i << 3) >> 3) return 0;
        uint32_t sv = (uint32_t)i << 3 | STAG_SMI;
        __builtin_memcpy(a->data + k * 4, &sv, 4);
        return 1;
    }
    double d = (double)i;
    __builtin_memcpy(a->data + k * 8, &d, 8);
    return 1;
}
IBEX_ALWAYS_INLINE int fm_store_f64(const FmArray *a, int64_t k, double d) {
    if (a->kind == FM_WORD) return fm_store_word(a, k, (uint32_t)js_to_i32(d));
    if (a->kind) {
        int64_t i;
        return fm_exact(d, &i) && fm_store_int(a, k, i);
    }
    uint64_t bits = f64_to_u64(d);
    __builtin_memcpy(a->data + k * 8, &bits, 8);
    return 1;
}
/* Append within the capacity or fill a hole. The storage does not move, so other open arrays stay valid.
 * Everything is checked before the store: the array opens again afterwards, so a store never runs twice.
 * `a` may be a failed open: only the result is written to it. */
static __attribute__((noinline, unused)) int fm_fill(VmState *vm, uint8_t *cage, uint64_t v, FmArray *a, int64_t k, double d) {
    if ((v & PTAG_MASK) != PTAG_OBJECT) return 0;
    uint8_t *o = cage + (uint32_t)v;
    uint32_t m = rd_u32(o), len = rd_u32(o + OFF_HDR_EXTRA), s = rd_u32(o + OFF_ARR_STORAGE);
    if ((m & (0xffu | FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY || (m >> 16) > 2u || !s ||
        rd_u32(o + OFF_ARR_PROPS) || k < 0 || k > len) return 0;
    if (k == len) {
        /* The capacity is in the header of both kinds of storage. */
        if (len >= rd_u32(cage + s + OFF_HDR_EXTRA) || !ibex_try_put_arr_append(vm, cage, (uint32_t)v, o, m, len, f64_to_u64(d))) return 0;
    } else if (m >> 16 != 2u || (k < rd_u32(cage + s + OFF_SVA_LEN) && rd_u32(cage + s + OFF_SVA_SLOTS + (size_t)k * 4u) != SV_EMPTY) ||
               !inline_arr_sv_put_fast(vm, cage, o, 2u, s, (uint32_t)k, f64_to_u64(d))) return 0;
    return fm_array(vm, cage, v, 1, a);
}
/* The slot of a property, if the site's cache has its place in the object or its prototype. */
IBEX_ALWAYS_INLINE int fm_slot(const VmState *vm, const uint8_t *cage, uint64_t v, const Pic4 *pic, uint32_t *sv) {
    if ((v & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *o = cage + (uint32_t)v;
    uint64_t hdr, key;
    __builtin_memcpy(&hdr, o, 8);
    __builtin_memcpy(&key, pic, 8);
    if (__builtin_expect(PIC_OWN_KEY(hdr) == key, 1)) {
        __builtin_memcpy(sv, o + OFF_OBJ_SLOTS + (size_t)pic->entries[0].slot * 4u, 4);
        return 1;
    }
    if ((uint8_t)hdr != CELL_OBJECT) return 0;
    *sv = aot_fl_pic_probe_sv(vm, cage, pic->entries, o, (uint32_t)(hdr >> 32), (uint16_t)(hdr >> 16));
    return *sv != SV_EMPTY;
}
/* Store a small integer into an own property that the site's cache describes. */
IBEX_ALWAYS_INLINE int fm_put_int(uint8_t *cage, uint64_t v, const Pic4 *pic, int64_t i) {
    if ((v & PTAG_MASK) != PTAG_OBJECT) return 0;
    uint8_t *o = cage + (uint32_t)v;
    uint64_t hdr, key;
    __builtin_memcpy(&hdr, o, 8);
    __builtin_memcpy(&key, pic, 8);
    if (PIC_OWN_KEY(hdr) != key || i != (int32_t)((uint32_t)i << 3) >> 3) return 0;
    uint32_t sv = (uint32_t)i << 3 | STAG_SMI;
    __builtin_memcpy(o + OFF_OBJ_SLOTS + (size_t)pic->entries[0].slot * 4u, &sv, 4);
    return 1;
}
IBEX_ALWAYS_INLINE int fm_put_f64(uint8_t *cage, uint64_t v, const Pic4 *pic, double d) {
    int64_t i;
    return fm_exact(d, &i) && fm_put_int(cage, v, pic, i);
}
/* The function of a closure of this module, if there is room for its frame. */
static inline uint32_t fm_callee(const VmState *vm, const uint8_t *cage, const CallFrame *fp, uint64_t f, int64_t regs) {
    if ((f & PTAG_MASK) != PTAG_OBJECT) return UINT32_MAX;
    uint64_t hdr;
    __builtin_memcpy(&hdr, cage + (uint32_t)f, 8);
    if ((uint8_t)hdr != CELL_CLOSURE || rd_u32(cage + (uint32_t)f + 20) != vm->cur_module_id || vm->aot_depth >= IBEX_AOT_MAX_DEPTH ||
        fp + 1 >= vm->frames_end || vm->reg_stack_end - (fp->regs + fp->num_regs) < regs) return UINT32_MAX;
    return (uint32_t)(hdr >> 32);
}
/* Run the rest of a typed callee from `pc`. Its registers are in the next frame already. */
static __attribute__((cold, noinline, unused)) int32_t fm_finish(VmState *vm, CallFrame *fp, uint64_t callee, uint64_t tv, uint32_t next,
        uint32_t argc, uint8_t dst, uint32_t pc, int32_t (*rest)(VmState *, CallFrame *, uint64_t *), uint64_t *ret) {
    const FuncExecMeta *fm = &vm->funcs[fp->fn_id];
    uint32_t id = rd_u32(vm->cage_base + (uint32_t)callee + 4);
    const FuncExecMeta *cm = &vm->funcs[id];
    CallFrame *n = fp + 1;
    *n = (CallFrame){ .saved_ip = fm->code + next, .saved_regs = fp->regs, .saved_ics = fm->ics, .regs = fp->regs + fp->num_regs,
        .closure = callee, .this_val = tv, .fn_id = id, .num_regs = (uint16_t)(argc > cm->num_regs ? argc : cm->num_regs),
        .dst_reg = dst, .argc = argc, .mod_id = vm->cur_module_id };
    if (argc > cm->num_regs) fill_undef_regs(n->regs, cm->num_regs, argc);
    vm->fp = n;
    vm->cur_ip = cm->code + pc;
    vm->aot_depth++;
    int32_t st = rest(vm, n, ret);
    vm->aot_depth--;
    if (st != DISPATCH_BUDGET) vm->fp = fp;
    return st;
}
/* 0 or 1, or 2 for two strings or bigints, whose contents decide. */
IBEX_ALWAYS_INLINE int fm_strict_eq(uint64_t a, uint64_t b) {
    if (a < FIRST_TAG_BITS || b < FIRST_TAG_BITS) return a < FIRST_TAG_BITS && b < FIRST_TAG_BITS && u64_to_f64(a) == u64_to_f64(b);
    if (a == b) return 1;
    uint64_t t = a & PTAG_MASK;
    return (t == PTAG_STRING || t == PTAG_BIGINT) && t == (b & PTAG_MASK) ? 2 : 0;
}
