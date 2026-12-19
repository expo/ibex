/* C runtime of whole-program code, emitted once per module after its tables (see emit.rs).
   Values live in C locals as int64_t, double, 0/1 or heap slots (SmallValue); objects are heap
   offsets. Nothing here collects garbage: when the nursery is full, as whenever code meets a
   case it does not handle, the running functions write their registers down (`wh_push`) and
   return, and the interpreter continues from there. */
extern void ibex_aot_wh_roots(VmState *vm, uint64_t *roots, size_t n) IBEX_COLD;
extern uint32_t ibex_aot_wh_atom(VmState *vm, const char *s, uint32_t n) IBEX_COLD;
extern uint32_t ibex_aot_wh_slot(VmState *vm, uint32_t obj, uint32_t atom) IBEX_COLD;
extern uint64_t ibex_aot_wh_step(VmState *vm, uint64_t from, uint32_t arg, uint32_t kind) IBEX_COLD;
extern uint32_t ibex_aot_wh_shapes(VmState *vm, uint64_t proto, const uint32_t *atoms, const uint16_t *fields, uint32_t n, uint32_t *out) IBEX_COLD;
extern int32_t ibex_aot_main_whole(const uint8_t *ibc_ptr, size_t ibc_len, uint64_t expected_hash, uint32_t abi_version, const IbexAotFn *fns_ptr, size_t num_fns, const uint8_t *caps);

#ifndef AOT_SHARES_SLOTS
#define AOT_SHARES_SLOTS 1
#endif
#define WH_COLD __attribute__((cold, noinline))
#define WH_INLINE IBEX_ALWAYS_INLINE
#define WH_LIKELY(x) __builtin_expect(!!(x), 1)
#define WH_RARE(x) __builtin_expect(!!(x), 0)
typedef struct { int64_t v; uint32_t st, fuel; } WhI;
typedef struct { double v; uint32_t st, fuel; } WhD;
typedef struct { uint32_t v, st, fuel; } WhS;
static VmState *wh_vm;
static CallFrame *wh_fp;
/* A new slice of fuel, unless something wants the program to stop at an exact point. */
WH_INLINE int wh_refuel(uint32_t *fuel, uint32_t need) {
    uint32_t n = ibex_aot_refill_fuel(wh_vm, *fuel, need);
    if (n) *fuel = n;
    return n != 0u;
}
/* A bounded log local to a single caller. It cannot survive a side exit,
 * collection or re-entry. All offsets are byte offsets in the current cage. */
enum { WH_MAX_COPIES = 128 };
typedef struct { uint32_t src, dst; } WhPair;
typedef struct {
    uint32_t receiver, cost, start, n, tracked, changed, nursery;
    uint64_t spent;
    WhPair pairs[WH_MAX_COPIES];
} WhCopies;
WH_INLINE int wh_replay(uint8_t *cage, WhCopies *c, uint32_t receiver, uint32_t *fuel) {
    /* A zero-length replay is valid only after every observed store
     * left the exact same slot bits, including the sign of zero. */
    if (c->cost && c->receiver == receiver && c->cost <= UINT32_MAX - 129u &&
        (*fuel > c->cost + 129u || wh_refuel(fuel, c->cost + 129u))) {
        for (uint32_t i = 0; i < c->n; i++) {
            uint32_t v = rd_u32(cage + c->pairs[i].src);
            memcpy(cage + c->pairs[i].dst, &v, 4);
        }
        *fuel -= c->cost;
        return 1;
    }
    c->cost = c->n = c->tracked = c->changed = 0;
    c->receiver = receiver;
    c->start = *fuel;
    c->spent = wh_vm->fuel_spent;
    c->nursery = wh_vm->nursery_ptr;
    return 0;
}
WH_INLINE void wh_record(WhCopies *c, uint32_t src, uint32_t dst) {
    if (c->n > WH_MAX_COPIES) return;
    if (c->n == WH_MAX_COPIES) { c->n++; return; }
    /* The immediately preceding store is the only intervening effect. */
    if (c->n && c->pairs[c->n - 1].dst == src) src = c->pairs[c->n - 1].src;
    c->pairs[c->n++] = (WhPair){src, dst};
}
WH_INLINE void wh_finish(WhCopies *c, uint32_t fuel) {
    /* A refill changes fuel_spent. Discard such a sample. */
    /* A mixed traversal may read a value changed by a copy. */
    if (c->nursery != wh_vm->nursery_ptr || (c->tracked && (c->changed || c->n))) return;
    if ((c->tracked || c->n) && c->n <= WH_MAX_COPIES && c->spent != UINT64_MAX && c->spent == wh_vm->fuel_spent && fuel < c->start)
        c->cost = c->start - fuel;
}

/* Objects typed code refers to by name, kept current by the garbage collector. */
static uint64_t wh_h[WH_NH + WH_NN + 1];
#define WH_STR WH_NH /* the strings of `wh_names` come after the objects */
static uint8_t wh_hok[WH_NH + 1];
/* Shapes of instances under construction: after 0, 1, .. fields. */
static uint32_t wh_sh[WH_NS + 1];
/* Address of each global variable, valid while `wh_gobj` and `wh_gov` are the global object
   and its overflow array. */
static uint32_t wh_ga[WH_NG + 1], wh_gobj, wh_gov, wh_gshape;
static int wh_ready;
/* Remaining entries into recursive groups before a precise side exit. */
static uint32_t wh_depth;
#define WH_FRAMES 4096u
typedef struct { uint32_t fn, pc, reg; uint8_t dst, len, n, ctor; uint32_t argc; uint64_t clos, self; } WhRec;
static WhRec wh_rec[WH_FRAMES];
static uint64_t wh_regs[WH_FRAMES * 16u];
static uint32_t wh_nrec, wh_nreg;
#ifdef WHCOUNT
#include <stdio.h>
#include <stdlib.h>
static uint32_t wh_cnt[65536][3], wh_ent[65536];
static void wh_report(void) {
    for (int i = 0; i < 65536; i++) if (wh_cnt[i][0]) fprintf(stderr, "stop fn %u pc %u: %u\n", wh_cnt[i][1], wh_cnt[i][2], wh_cnt[i][0]);
    for (int i = 0; i < 65536; i++) if (wh_ent[i]) fprintf(stderr, "enter fn %d: %u\n", i, wh_ent[i]);
}
#endif
/* Note the frame of a function that gives up at `pc`, or whose callee did (`len` > 0: it
   returned from there to the instruction after, storing to `dst`). Returns its registers. */
static WH_COLD uint64_t *wh_push(uint32_t fn, uint32_t n, uint32_t pc, uint32_t len, uint32_t dst, uint32_t ctor) {
#ifdef WHCOUNT
    if (!len) { uint32_t h = (fn * 7919u + pc) & 65535u; if (!wh_cnt[h][0]++) { wh_cnt[h][1] = fn; wh_cnt[h][2] = pc; } }
#endif
    WhRec *r = &wh_rec[wh_nrec++];
    uint64_t *g = wh_regs + wh_nreg;
    *r = (WhRec){fn, pc, wh_nreg, (uint8_t)dst, (uint8_t)len, (uint8_t)n, (uint8_t)ctor, 0u, 0u, ETAG_UNDEFINED};
    wh_nreg += n;
    for (uint32_t i = 0; i < n; i++) g[i] = ETAG_UNDEFINED;
    return g;
}
/* The called function's closure and receiver, known to its caller. */
static WH_COLD void wh_callee(uint64_t clos, uint64_t self, uint32_t argc, uint32_t ctor) {
    WhRec *r = &wh_rec[wh_nrec - 1u];
    r->clos = clos; r->self = self; r->argc = argc; r->ctor = (uint8_t)ctor;
}
WH_INLINE int32_t wh_smi(uint32_t s) { return (int32_t)s >> 3; }
WH_INLINE int wh_is_smi(uint32_t s) { return (s & 7u) == STAG_SMI; }
WH_INLINE uint32_t wh_tag(int64_t i) { return (uint32_t)i << 3 | STAG_SMI; }
WH_INLINE int wh_fits(int64_t i) { return (uint64_t)(i + 268435456) < 536870912u; }
static WH_COLD uint64_t wh_big(const uint8_t *cage, uint32_t s) { return unpack_sv(cage, s); }
WH_INLINE uint64_t wh_val(const uint8_t *cage, uint32_t s) { return (s & 7u) == 0u ? PTAG_OBJECT | s : wh_big(cage, s); }
WH_INLINE uint64_t wh_dbits(double d) { return d != d ? CANONICAL_NAN_BITS : f64_to_u64(d); }
/* Slot of a number box in the nursery, 0 when it is full. */
WH_INLINE uint32_t wh_number(double d) {
    VmState *vm = wh_vm; uint32_t off = vm->nursery_ptr;
    if (WH_RARE(off > vm->nursery_end || vm->nursery_end - off < 16u)) return 0u;
    vm->nursery_ptr = off + 16u;
    uint64_t h = CELL_BOXED_DOUBLE, b = wh_dbits(d);
    memcpy(vm->cage_base + off, &h, 8); memcpy(vm->cage_base + off + 8u, &b, 8);
    return off | STAG_BOXED_DOUBLE;
}
/* Slot form of a number; 0 when a box is needed and the nursery is full. */
WH_INLINE uint32_t wh_of_int(int64_t i) { return WH_LIKELY(wh_fits(i)) ? wh_tag(i) : wh_number((double)i); }
WH_INLINE uint32_t wh_of_dbl(double d) {
    uint32_t s;
    if (pack_sv_noalloc(wh_dbits(d), &s)) return s;
    return wh_number(d);
}
WH_INLINE uint32_t wh_of_bool(int b) { return b ? SV_TRUE : SV_FALSE; }
/* Number in slot form `s` as a double; 0 when it is none. */
static WH_COLD int wh_dbl_slow(const uint8_t *cage, uint32_t s, double *d) {
    uint64_t u = unpack_sv(cage, s);
    if (s == SV_UNDEFINED) { *d = __builtin_nan(""); return 0; }
    if (u >= FIRST_TAG_BITS) return 0;
    memcpy(d, &u, 8);
    return 1;
}
WH_INLINE int wh_dbl(const uint8_t *cage, uint32_t s, double *d) {
    if (wh_is_smi(s)) { *d = (double)wh_smi(s); return 1; }
    if ((s & 7u) == STAG_BOXED_DOUBLE) { memcpy(d, cage + (s & ~7u) + OFF_BD_VALUE, 8); return 1; }
    if (sv_is_fraction(s)) { *d = sv_fraction(s); return 1; }
    return wh_dbl_slow(cage, s, d);
}
/* Integer in slot form `s`; 0 when it is none. */
static WH_COLD int wh_int_slow(const uint8_t *cage, uint32_t s, int64_t *i) {
    double d;
    if (!wh_dbl_slow(cage, s, &d) || !(d >= -9007199254740992.0 && d <= 9007199254740992.0) || d != (double)(int64_t)d || (d == 0.0 && signbit(d))) return 0;
    *i = (int64_t)d;
    return 1;
}
WH_INLINE int wh_int(const uint8_t *cage, uint32_t s, int64_t *i) {
    if (WH_LIKELY(wh_is_smi(s))) { *i = wh_smi(s); return 1; }
    return wh_int_slow(cage, s, i);
}
static WH_COLD int32_t wh_wrap_slow(double d) {
    if (!(d - d == 0.0)) return 0;
    double m = fmod(trunc(d), 4294967296.0);
    return (int32_t)(uint32_t)(int64_t)m;
}
WH_INLINE int32_t wh_wrap(double d) {
    return WH_LIKELY(d > -9007199254740992.0 && d < 9007199254740992.0) ? (int32_t)(int64_t)d : wh_wrap_slow(d);
}
/* `a + b` when one is a string and neither an object; 0 when the general code must do it. */
static __attribute__((noinline)) uint32_t wh_concat(uint8_t *cage, uint32_t a, uint32_t b) {
    /* The full addition helper can collect, leaving unrooted C locals stale.
       Only the non-collecting primitive fast path is safe inside a region. */
    uint64_t r;
    uint32_t s;
    if (!ibex_aot_try_add(wh_vm, cage, unpack_sv(cage, a), unpack_sv(cage, b), &r)) return 0u;
    return pack_sv_noalloc(r, &s) ? s : 0u;
}
/* @ref LLP 0024#33-static-whole-program-aot — a flat Latin-1 prefix
 * and a nonnegative small integer need only one nursery allocation. */
IBEX_ALWAYS_INLINE uint32_t wh_digits(uint8_t *cage, uint32_t a, int64_t i, const uint8_t *prefix, uint32_t len) {
    if (WH_RARE((uint64_t)i > 9999u)) return wh_concat(cage, a, wh_tag(i));
    uint32_t n = (uint32_t)i, k = 1u + (n >= 10u) + (n >= 100u) + (n >= 1000u);
    uint32_t total = len + k, size = (16u + total + 7u) & ~7u, off = wh_vm->nursery_ptr;
    if (WH_RARE(off > wh_vm->nursery_end || wh_vm->nursery_end - off < size)) return 0;
    wh_vm->nursery_ptr = off + size;
    uint8_t *q = cage + off;
    uint64_t h = (uint64_t)total << 32, h0 = h | CELL_STRING_INLINE;
    memcpy(q, &h0, 8); memcpy(q + 8, &h, 8);
    memcpy(q + 16, prefix, len);
    do { q[16 + len + --k] = (uint8_t)('0' + n % 10); n /= 10; } while (k);
    return off | STAG_STRING;
}
WH_INLINE uint32_t wh_suffix(uint8_t *cage, uint32_t a, int64_t i) {
    if (WH_RARE((uint64_t)i > 9999u || (a & 7u) != STAG_STRING)) return wh_concat(cage, a, wh_tag(i));
    const uint8_t *p = cage + (a & ~7u);
    uint32_t len = rd_u32(p + 4);
    if (WH_RARE((rd_u32(p) & (0xffu | FLAG_TWO_BYTE)) != CELL_STRING_INLINE || len > 16u))
        return wh_concat(cage, a, wh_tag(i));
    return wh_digits(cage, a, i, p + 16, len);
}
WH_INLINE int wh_truthy(const uint8_t *cage, uint32_t s) {
    if ((s & 7u) == STAG_OBJECT) return 1;
    if (s == SV_TRUE) return 1;
    if (s == SV_FALSE || s == SV_NULL || s == SV_UNDEFINED) return 0;
    if (wh_is_smi(s)) return s != STAG_SMI;
    return inline_truthy(wh_vm, cage, unpack_sv(cage, s));
}
/* `===`, or `==` between values that do not need a conversion. */
static WH_COLD int wh_same_slow(const uint8_t *cage, uint32_t a, uint32_t b) {
    if ((a & 7u) == STAG_STRING && (b & 7u) == STAG_STRING) return ibex_aot_str_eq(wh_vm, cage, unpack_sv(cage, a), unpack_sv(cage, b)) != 0u;
    double x, y;
    if (wh_dbl(cage, a, &x) && wh_dbl(cage, b, &y)) return x == y;
    return (a & 7u) == STAG_BIGINT && (b & 7u) == STAG_BIGINT ? -1 : 0;
}
WH_INLINE int wh_same(const uint8_t *cage, uint32_t a, uint32_t b) {
    if (a == b) return (a & 7u) != STAG_BOXED_DOUBLE ? 1 : wh_same_slow(cage, a, b);
    if ((a & 7u) != (b & 7u)) return 0;
    if ((a & 7u) == STAG_OBJECT || (a & 7u) == STAG_SMI || (a & 7u) == 7u) return 0;
    return wh_same_slow(cage, a, b);
}
WH_INLINE int wh_alike(const uint8_t *cage, uint32_t a, uint32_t b) {
    if (a == SV_NULL || a == SV_UNDEFINED) return b == SV_NULL || b == SV_UNDEFINED;
    return wh_same(cage, a, b);
}
/* Index of `typeof s` in `JTypeOf` order, for everything but a proxy. */
static WH_COLD uint32_t wh_typeof(const uint8_t *cage, uint32_t s) {
    static const uint8_t t[8] = {0, 4, 6, 3, 3, 1, 5, 3};
    if ((s & 7u) == STAG_OBJECT) return cage[s] == CELL_CLOSURE || cage[s] == CELL_NATIVE_FN ? 7u : 1u;
    return s == SV_UNDEFINED ? 0u : s == SV_NULL ? 1u : s == SV_TRUE || s == SV_FALSE ? 2u : t[s & 7u];
}
#define WH_SLOT(o, k) (cage + (o) + OFF_OBJ_SLOTS + 4u * (k))
#define WH_GET(o, k) rd_u32(WH_SLOT(o, k))
#define WH_SET(o, k, v) do { uint32_t x_ = (v); memcpy(WH_SLOT(o, k), &x_, 4); } while (0)
#define WH_PROTO(o) rd_u32(cage + (o) + OFF_OBJ_PROTO)
#define WH_H(k) ((uint32_t)wh_h[k])
WH_INLINE void wh_barrier(uint8_t *cage, uint32_t o, uint32_t v) {
    VmState *vm = wh_vm;
    if (WH_RARE(o - vm->nursery_start >= vm->nursery_size)) check_write_barrier(vm, cage, o, v);
}
/* A new object with room for `cap` fields and none set. */
WH_INLINE uint32_t wh_alloc(uint8_t *cage, uint32_t cap, uint32_t shape, uint32_t proto) {
    VmState *vm = wh_vm; uint32_t off = vm->nursery_ptr, size = 16u + cap * 4u;
    if (WH_RARE(off > vm->nursery_end || vm->nursery_end - off < size)) return 0u;
    vm->nursery_ptr = off + size;
    uint64_t w0 = (uint64_t)(CELL_OBJECT | cap << 16) | (uint64_t)shape << 32, w1 = (uint64_t)proto << 32, e = (uint64_t)SV_EMPTY << 32 | SV_EMPTY;
    memcpy(cage + off, &w0, 8); memcpy(cage + off + 8u, &w1, 8);
    for (uint32_t i = 0; i < cap; i += 2u) memcpy(cage + off + 16u + 4u * i, &e, 8);
    return off;
}
/* Elements. `wh_at` gives the slot at index i, SV_EMPTY for a hole or past the end. */
static WH_COLD uint32_t wh_at_dbl(const uint8_t *e, int64_t i) {
    double d; uint32_t s; memcpy(&d, e + 8 * i, 8);
    if (pack_sv_noalloc(f64_to_u64(d), &s)) return s;
    s = wh_number(d);
    return s ? s : SV_UNDEFINED | 0x100u; /* no such value: the caller's check fails */
}
WH_INLINE uint32_t wh_at(const uint8_t *cage, uint32_t a, int64_t i) {
    const uint8_t *p = cage + a;
    if (WH_RARE((uint64_t)i >= rd_u32(p + 4))) return SV_EMPTY;
    uint32_t st = rd_u32(p + 12);
    if (WH_RARE(!st || (uint64_t)i >= rd_u32(cage + st + 8))) return SV_EMPTY;
    if (WH_RARE(rd_u32(p) >> 16 == 0u)) return wh_at_dbl(cage + st + 16, i);
    return rd_u32(cage + st + 16 + 4 * (size_t)i);
}
typedef struct { uint32_t array, len, data; } WhView;
WH_INLINE WhView wh_view(const uint8_t *cage, uint32_t a) {
    uint32_t len = rd_u32(cage + a + 4), st = rd_u32(cage + a + 12);
    int packed = st && rd_u32(cage + a) >> 16 == 1u && len == rd_u32(cage + st + 8);
    return (WhView){a, len, packed ? st + 16u : 0u};
}
WH_INLINE uint32_t wh_view_at(const uint8_t *cage, WhView view, int64_t i) {
    if (WH_LIKELY(view.data && (uint64_t)i < view.len)) return rd_u32(cage + view.data + 4 * (size_t)i);
    uint32_t v = wh_at(cage, view.array, i);
    return v == SV_EMPTY ? SV_UNDEFINED : v;
}
static int64_t wh_append(uint8_t *cage, uint32_t a, uint32_t v);
/* Store to a hole below the length, or one past the end. */
static __attribute__((noinline)) int wh_put_new(uint8_t *cage, uint32_t a, int64_t i, uint32_t v) {
    VmState *vm = wh_vm; uint8_t *p = cage + a; uint32_t m = rd_u32(p), st = rd_u32(p + 12), len = rd_u32(p + 4), e = SV_EMPTY;
    if ((uint64_t)i == len) return wh_append(cage, a, v) != 0;
    if ((uint64_t)i > len || m >> 16 != 2u || !st || (uint64_t)i >= rd_u32(cage + st + 4) || (m & (FLAG_FROZEN | FLAG_NON_EXTENSIBLE | FLAG_ARRAY_HAS_INDEX_PROPS)) || vm->array_push_clean_epoch != vm->proto_epoch || rd_u32(p + 8) != vm->array_proto) return 0;
    uint32_t n = rd_u32(cage + st + 8);
    for (; n <= (uint64_t)i; n++) memcpy(cage + st + 16 + 4 * (size_t)n, &e, 4);
    memcpy(cage + st + 8, &n, 4);
    memcpy(cage + st + 16 + 4 * (size_t)i, &v, 4);
    wh_barrier(cage, st, v);
    return 1;
}
WH_INLINE int wh_put(uint8_t *cage, uint32_t a, int64_t i, uint32_t v) {
    uint8_t *p = cage + a; uint32_t m = rd_u32(p), st = rd_u32(p + 12), ek = m >> 16;
    if (WH_RARE((uint64_t)i >= rd_u32(p + 4) || !st || (uint64_t)i >= rd_u32(cage + st + 8) || (m & (FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS)))) return wh_put_new(cage, a, i, v);
    if (WH_RARE(ek == 0u)) {
        if (!wh_is_smi(v)) return 0;
        double d = wh_smi(v); memcpy(cage + st + 16 + 8 * (size_t)i, &d, 8);
        return 1;
    }
    if (WH_RARE(rd_u32(cage + st + 16 + 4 * (size_t)i) == SV_EMPTY)) return wh_put_new(cage, a, i, v);
    memcpy(cage + st + 16 + 4 * (size_t)i, &v, 4);
    wh_barrier(cage, st, v);
    return 1;
}
static WH_COLD int wh_grow(uint8_t *cage, uint32_t a, uint32_t v) {
    VmState *vm = wh_vm; uint8_t *p = cage + a; uint32_t m = rd_u32(p), len = rd_u32(p + 4);
    if ((m >> 16) > 2u || len > 64000u || (m & (FLAG_FROZEN | FLAG_NON_EXTENSIBLE))) return 0;
    uint64_t u = unpack_sv(cage, v);
    return ibex_aot_try_array_push(vm, cage, PTAG_OBJECT | a, u) || ibex_try_array_push_grow_1(vm, cage, a, p, m, len, rd_u32(p + 12), u);
}
/* A push followed by a pop leaves both the layout and the contents intact. */
WH_INLINE int wh_balanced(const uint8_t *cage, uint32_t a) {
    const uint8_t *p = cage + a;
    uint32_t len = rd_u32(p + 4), st = rd_u32(p + 12);
    return (rd_u32(p) & (0xffff0000u | FLAG_FROZEN | FLAG_NON_EXTENSIBLE | FLAG_ARRAY_HAS_INDEX_PROPS)) == 1u << 16 &&
           st && len < rd_u32(cage + st + 4) && rd_u32(cage + st + 8) == len;
}
/* Append v; the new length, or 0 when the general code must do it. */
IBEX_ALWAYS_INLINE int64_t wh_append_(uint8_t *cage, uint32_t a, uint32_t v) {
    uint8_t *p = cage + a; uint32_t len = rd_u32(p + 4), st = rd_u32(p + 12), n = len + 1u;
    if (WH_LIKELY((rd_u32(p) & (0xffff0000u | FLAG_FROZEN | FLAG_NON_EXTENSIBLE)) == 1u << 16 && st && len < rd_u32(cage + st + 4) && rd_u32(cage + st + 8) == len)) {
        memcpy(cage + st + 16 + 4 * (size_t)len, &v, 4);
        memcpy(cage + st + 8, &n, 4); memcpy(p + 4, &n, 4);
        wh_barrier(cage, st, v);
        return n;
    }
    return wh_grow(cage, a, v) ? n : 0;
}
static int64_t wh_append(uint8_t *cage, uint32_t a, uint32_t v) { return wh_append_(cage, a, v); }
/* Remove the last element: its slot, or SV_EMPTY when the general code must do it. */
WH_INLINE uint32_t wh_pop(uint8_t *cage, uint32_t a) {
    uint8_t *p = cage + a; uint32_t len = rd_u32(p + 4), st = rd_u32(p + 12), e = SV_EMPTY;
    if (WH_RARE(!len)) return SV_UNDEFINED;
    if (WH_RARE((rd_u32(p) & (0xffff0000u | FLAG_FROZEN | FLAG_NON_EXTENSIBLE)) != 1u << 16 || !st || rd_u32(cage + st + 8) != len)) return SV_EMPTY;
    uint8_t *s = cage + st + 16 + 4 * (size_t)--len; uint32_t v = rd_u32(s);
    if (WH_RARE(v == SV_EMPTY)) return SV_EMPTY;
    memcpy(s, &e, 4); memcpy(cage + st + 8, &len, 4); memcpy(p + 4, &len, 4);
    return v;
}
/* `new Array()` and `new Array(n)`: 0 when the general code must do it. */
WH_INLINE uint32_t wh_array(uint8_t *cage, int64_t n, int objects) {
    /* @ref LLP 0024#33-static-whole-program-aot — choose the initial backing
     * only. Later stores still use the ordinary representation checks. */
    int numeric = n < 0 && !objects;
    if (objects) n = 0;
    VmState *vm = wh_vm;
    uint32_t off = vm->nursery_ptr, cap = n < 4 ? 4u : (uint32_t)n, sz = numeric ? 48u : (16u + cap * 4u + 7u) & ~7u;
    if (WH_RARE(n > 1024 || off > vm->nursery_end || vm->nursery_end - off < sz + 24u)) return 0u;
    uint32_t arr = off + sz;
    vm->nursery_ptr = arr + 24u;
    uint64_t s0 = numeric ? (uint64_t)CELL_DOUBLE_ARRAY | 4ull << 32 : (uint64_t)CELL_SV_ARRAY | (uint64_t)cap << 32, s1 = 0;
    memcpy(cage + off, &s0, 8); memcpy(cage + off + 8u, &s1, 8);
    uint32_t e = SV_EMPTY;
    for (uint32_t i = 0; n >= 0 && i < cap; i++) memcpy(cage + off + 16u + 4u * i, &e, 4);
    uint64_t w0 = numeric ? (uint64_t)CELL_ARRAY : (uint64_t)(CELL_ARRAY | (objects ? 1u : 2u) << 16) | (uint64_t)n << 32, w1 = (uint64_t)vm->array_proto | (uint64_t)off << 32, w2 = (uint64_t)vm->empty_shape_id << 32;
    memcpy(cage + arr, &w0, 8); memcpy(cage + arr + 8u, &w1, 8); memcpy(cage + arr + 16u, &w2, 8);
    return arr;
}
/* Slot of own property `n` of object o (an index of `wh_names`), through a one-entry cache. */
typedef struct { uint32_t shape, slot; } WhIc;
static WH_COLD uint32_t wh_find(const uint8_t *cage, uint32_t o, uint32_t n, WhIc *ic) {
    uint32_t slot = ibex_aot_wh_slot(wh_vm, o, wh_atoms[n]);
    if (slot < UINT32_MAX - 1u) { ic->shape = rd_u32(cage + o + 4); ic->slot = slot; }
    return slot;
}
/* Value of own property n of o; SV_EMPTY when it has none that can be read here. */
WH_INLINE uint32_t wh_own(const uint8_t *cage, uint32_t o, uint32_t n, WhIc *ic) {
    uint32_t slot = WH_LIKELY(rd_u32(cage + o + 4) == ic->shape) ? ic->slot : wh_find(cage, o, n, ic);
    uint32_t cap = rd_u32(cage + o) >> 16;
    if (WH_LIKELY(slot < cap)) return WH_GET(o, slot);
    if (slot >= UINT32_MAX - 1u) return SV_EMPTY;
    uint32_t ov = rd_u32(cage + o + OFF_OBJ_OVERFLOW);
    return ov && slot - cap < rd_u32(cage + ov + OFF_SVA_LEN) ? rd_u32(cage + ov + OFF_SVA_SLOTS + 4u * (slot - cap)) : SV_EMPTY;
}
/* Store to existing own property n of o: 0 when it has none. */
WH_INLINE int wh_set_own(uint8_t *cage, uint32_t o, uint32_t n, uint32_t v, WhIc *ic) {
    uint32_t slot = WH_LIKELY(rd_u32(cage + o + 4) == ic->shape) ? ic->slot : wh_find(cage, o, n, ic);
    uint32_t cap = rd_u32(cage + o) >> 16, at = o;
    if (slot >= UINT32_MAX - 1u) return 0;
    if (slot >= cap) {
        at = rd_u32(cage + o + OFF_OBJ_OVERFLOW);
        if (!at || slot - cap >= rd_u32(cage + at + OFF_SVA_LEN)) return 0;
        slot -= cap;
    }
    memcpy(cage + at + 16u + 4u * slot, &v, 4);
    wh_barrier(cage, at, v);
    return 1;
}
/* First entry: look up the names and register the handles. */
static WH_COLD int wh_start(VmState *vm) {
#ifdef WHCOUNT
    if (!wh_vm) atexit(wh_report);
#endif
    wh_vm = vm;
    for (unsigned i = 0; i < sizeof wh_cap / sizeof wh_cap[0]; i++) if (vm->funcs[wh_cap[i].fn].ctor_inline_cap < wh_cap[i].cap) {
#ifdef WHCOUNT
        fprintf(stderr, "cap fn %u\n", wh_cap[i].fn);
#endif
        return 0;
    }
    for (unsigned i = 0; i < WH_NN; i++) if ((wh_atoms[i] = ibex_aot_wh_atom(vm, wh_names[i].s, wh_names[i].n)) == UINT32_MAX) return 0;
    for (unsigned i = 0; i <= WH_NH + WH_NN; i++) wh_h[i] = ETAG_UNDEFINED;
    ibex_aot_wh_roots(vm, wh_h, WH_NH + WH_NN);
    for (unsigned i = 0; i < WH_NN; i++) wh_h[WH_STR + i] = ibex_aot_wh_step(vm, ETAG_UNDEFINED, wh_atoms[i], 2u);
    return wh_ready = 1;
}
static WH_COLD int wh_globals(VmState *vm) {
    const uint8_t *cage = vm->cage_base; uint32_t g = vm->global_obj, cap = rd_u32(cage + g) >> 16, ov = rd_u32(cage + g + OFF_OBJ_OVERFLOW);
    for (unsigned k = 0; k < WH_NG; k++) {
        uint32_t slot = ibex_aot_wh_slot(vm, g, wh_atoms[wh_gn[k]]);
        wh_ga[k] = slot < cap ? g + OFF_OBJ_SLOTS + 4u * slot : slot >= UINT32_MAX - 1u || !ov || slot - cap >= rd_u32(cage + ov + OFF_SVA_LEN) ? 0u : ov + OFF_SVA_SLOTS + 4u * (slot - cap);
    }
    wh_gobj = g; wh_gov = ov; wh_gshape = rd_u32(cage + g + 4);
    return 1;
}
/* Find the object behind handle k (and those on the way to it). */
static WH_COLD int wh_resolve(VmState *vm, uint32_t k) {
    if (wh_hok[k]) return 1;
    const WhPath *p = &wh_path[k];
    if (p->up && !wh_resolve(vm, p->up - 1u)) return 0;
    uint64_t v = ibex_aot_wh_step(vm, p->up ? wh_h[p->up - 1u] : PTAG_OBJECT | vm->global_obj, p->kind == 0u ? wh_atoms[p->arg] : p->arg, p->kind);
    if ((v & PTAG_MASK) != PTAG_OBJECT || (p->fn != UINT32_MAX && (vm->cage_base[(uint32_t)v] != CELL_CLOSURE || rd_u32(vm->cage_base + (uint32_t)v + 4) != p->fn))) return 0;
    wh_h[k] = v;
    if (p->shapes && !ibex_aot_wh_shapes(vm, v, wh_atoms, wh_fields + wh_sho[p->shapes - 1u], wh_sho[p->shapes] - wh_sho[p->shapes - 1u] - 1u, wh_sh + wh_sho[p->shapes - 1u])) return 0;
    wh_hok[k] = 1;
    return 1;
}
/* Whether root r can run: everything its call tree names exists, and there is room. */
static WH_COLD int wh_prepare(VmState *vm, const uint16_t *need, unsigned n, const uint16_t *globals, unsigned ng) {
    if (!wh_ready && !wh_start(vm)) return 0;
    for (unsigned i = 0; i < n; i++) if (!wh_resolve(vm, need[i])) {
#ifdef WHCOUNT
        static int n_; if (n_++ < 20) fprintf(stderr, "handle %u missing\n", need[i]);
#endif
        return 0;
    }
    wh_globals(vm);
    for (unsigned i = 0; i < ng; i++) if (!wh_ga[globals[i]]) {
#ifdef WHCOUNT
        static int n_; if (n_++ < 20) fprintf(stderr, "global %s missing\n", wh_names[wh_gn[globals[i]]].s);
#endif
        return 0;
    }
    return 1;
}
WH_INLINE int wh_enter(VmState *vm, CallFrame *fp, size_t frames, size_t regs, uint32_t depth) {
    if (WH_RARE(vm->fuel_remaining_u64 != UINT64_MAX || vm->gc_stress || vm->fuel_budget_left <= 2u)) return 0;
    if (WH_RARE(frames > WH_FRAMES || regs > sizeof(wh_regs) / sizeof(*wh_regs) ||
                frames > (size_t)(vm->frames_end - fp) ||
                regs > (size_t)(vm->reg_stack_end - (fp->regs + fp->num_regs)))) return 0;
    wh_depth = depth;
    wh_fp = fp;
    const uint8_t *g = vm->cage_base + vm->global_obj;
    if (WH_RARE(vm->global_obj != wh_gobj || rd_u32(g + OFF_OBJ_OVERFLOW) != wh_gov || rd_u32(g + 4) != wh_gshape)) wh_globals(vm);
    return 1;
}
/* Turn the noted frames into interpreter frames from fp on, and continue there. */
static WH_COLD int32_t wh_leave(VmState *vm, CallFrame *fp, uint64_t *out_ret) {
    CallFrame *f = fp;
    uint32_t n = wh_nrec;
    for (uint32_t i = n; i-- > 0u; ) {
        const WhRec *r = &wh_rec[i];
        if (i + 1u < n) {
            const WhRec *c = &wh_rec[i + 1u];
            CallFrame *o = f++;
            f->saved_ip = vm->funcs[c->fn].code + c->pc + c->len; f->saved_regs = o->regs; f->saved_ics = vm->funcs[c->fn].ics;
            f->regs = o->regs + o->num_regs; f->closure = r->clos; f->this_val = r->self;
            f->fn_id = r->fn; f->num_regs = r->n; f->dst_reg = c->dst; f->call_len = c->len;
            f->argc = r->argc; f->mod_id = vm->cur_module_id | (r->ctor ? 0x80000000u : 0u);
        }
        memcpy(f->regs, wh_regs + r->reg, (size_t)r->n * 8u);
    }
    vm->fp = f;
    vm->cur_ip = vm->funcs[wh_rec[0].fn].code + wh_rec[0].pc;
    wh_nrec = wh_nreg = 0u;
    return ibex_aot_resume_interpreted(vm, fp, out_ret);
}
