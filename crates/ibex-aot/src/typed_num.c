/* Runtime of the bodies that keep numbers in C locals (typed_num.rs). A register is a slot `r` and
   a double `d`: while `r` is SV_DBL the value is `d`. `k` is one more than the class the object in
   `r` was last seen to have, 0 when nobody looked.
   @ref LLP 0024#118-numbers-in-registers — bodies with unboxed numbers */
#define SV_DBL 247u
static TY_COLD int tn_box_slow(VmState *vm) { (void)vm; ty_cur->misses--; return 0; }
/* Make `r` a slot that holds the same number. Fails when the nursery is full. */
IBEX_ALWAYS_INLINE int tn_box(VmState *vm, uint8_t *cage, uint32_t *r, double d) {
    return __builtin_expect(try_pack_sv_fast(vm, cage, f64_to_u64(d), r), 1) ? 1 : tn_box_slow(vm);
}
IBEX_ALWAYS_INLINE int tn_num(const uint8_t *cage, uint32_t r, double d, double *x) {
    if (r == SV_DBL) { *x = d; return 1; }
    if ((r & STAG_MASK) == STAG_BOXED_DOUBLE) { memcpy(x, cage + (r & ~7u) + OFF_BD_VALUE, 8); return 1; }
    *x = (double)ty_int(r);
    return (r & STAG_MASK) == STAG_SMI;
}
IBEX_ALWAYS_INLINE uint32_t tn_truthy(VmState *vm, const uint8_t *cage, uint32_t r, double d) {
    return r == SV_DBL ? d == d && d != 0.0 : ty_truthy(vm, cage, r);
}
/* The register as ordinary code holds it. */
IBEX_ALWAYS_INLINE uint64_t tn_reg(VmState *vm, const uint8_t *cage, uint32_t r, double d) {
    return r == SV_DBL ? f64_to_u64(d) : ty_box(vm, cage, r);
}
/* No cell and no slot parameter holds the reserved value. */
IBEX_ALWAYS_INLINE uint32_t tn_slot(uint32_t v) { if (v == SV_DBL) __builtin_unreachable(); return v; }
#define TN_W(i) regs[i] = tn_reg(vm, cage, r##i, d##i);
#define TN_U(i) regs[i] = ETAG_UNDEFINED;
/* Ordinary code goes on at `ip`. */
static TY_COLD void tn_exit(VmState *vm, CallFrame *fp, uint32_t budget, const uint8_t *ip) {
    vm->cur_ip = ip; vm->fp = fp; vm->fuel_budget_left = budget; ty_cur->misses++;
}
#define TN_CMP(name, OP) IBEX_ALWAYS_INLINE uint32_t name(const uint8_t *cage, uint32_t a, double da, uint32_t b, double db) { \
    if (((a & 7u) == STAG_SMI) & ((b & 7u) == STAG_SMI)) return ty_int(a) OP ty_int(b); \
    double x, y; return __builtin_expect(tn_num(cage, a, da, &x) && tn_num(cage, b, db, &y), 1) ? x OP y : 2u; }
TN_CMP(tn_lt, <) TN_CMP(tn_le, <=) TN_CMP(tn_gt, >) TN_CMP(tn_ge, >=)
IBEX_ALWAYS_INLINE uint32_t tn_eq(VmState *vm, const uint8_t *cage, int strict, uint32_t a, double da, uint32_t b, double db) {
    if (a != SV_DBL && b != SV_DBL) return ty_eq(vm, cage, strict, a, b);
    double x, y;
    return tn_num(cage, a, da, &x) && tn_num(cage, b, db, &y) ? x == y : strict ? 0u : 2u;
}
IBEX_ALWAYS_INLINE int tn_fam(const uint8_t *cage, uint32_t v, unsigned c) {
    return rd_u32(cage + v + OFF_OBJ_PROTO) == ty_pv[c] && ty_ec[ty_ent(cage, v)] == c + 1u;
}
/* One more than the class in mask that v belongs to, learning its shape, or 0. */
static TY_COLD uint32_t tn_learn(VmState *vm, uint32_t v, uint32_t mask) {
    if ((v & 7u) || !v) return 0;
    uint64_t q = ty_shape(vm->cage_base, v);
    if (!ty_learn(vm, v, q, mask)) return 0;
    for (unsigned c = 0; c < TY_NC; c++)
        if ((mask >> c & 1u) && ((TY_FIXED >> c & 1u) ? ty_s[c] == q : tn_fam(vm->cage_base, v, c))) return c + 1u;
    return 0;
}
/* Own data property of a plain object of unknown class, through the last shape seen at the site. */
static TY_COLD int tn_own_slow(VmState *vm, uint32_t o, TnSite *s, uint32_t sid, uint32_t *out) {
    const uint8_t *cage = vm->cage_base;
    if ((o & 7u) || !o || cage[o] != CELL_OBJECT) return 0;
    uint64_t h; memcpy(&h, cage + o, 8);
    uint32_t slot = ibex_aot_ty_read_slot(vm, o, sid);
    if (slot >= UINT32_MAX - 1u) return 0;
    if (slot < (uint16_t)(h >> 16)) { s->nshape = ~(uint32_t)(h >> 32); s->slot = slot; }
    return inline_read_own_sv(cage, cage + o, (uint16_t)(h >> 16), slot, out);
}
IBEX_ALWAYS_INLINE int tn_own(VmState *vm, const uint8_t *cage, uint32_t o, TnSite *s, uint32_t sid, uint32_t *out) {
    if (__builtin_expect(!(o & 7u) && o, 1)) {
        uint64_t h; memcpy(&h, cage + o, 8);
        if (__builtin_expect((uint8_t)h == CELL_OBJECT && ~(uint32_t)(h >> 32) == s->nshape && s->slot < (uint16_t)(h >> 16), 1)) {
            *out = rd_u32(cage + o + OFF_OBJ_SLOTS + 4u * s->slot);
            return 1;
        }
    }
    return tn_own_slow(vm, o, s, sid, out);
}
static inline double tn_pow(double x, double y) {
    if (y != y) return NAN;
    if (y == 0.0) return 1.0;
    if (x != x || (fabs(x) == 1.0 && isinf(y))) return NAN;
    if (y == 2.0) return x * x;
    if (y == 0.5) return x == 0.0 ? 0.0 : isinf(x) && x < 0.0 ? INFINITY : sqrt(x);
    return pow(x, y);
}
IBEX_ALWAYS_INLINE double tn_max(double x, double y) {
    return x != x || y != y ? NAN : x == 0.0 && y == 0.0 ? u64_to_f64(f64_to_u64(x) & f64_to_u64(y)) : y > x ? y : x;
}
IBEX_ALWAYS_INLINE double tn_min(double x, double y) {
    return x != x || y != y ? NAN : x == 0.0 && y == 0.0 ? u64_to_f64(f64_to_u64(x) | f64_to_u64(y)) : y < x ? y : x;
}
IBEX_ALWAYS_INLINE TyRet tn_ret(double d, uint32_t budget) {
    uint64_t u = f64_to_u64(d);
    return (TyRet){(uint32_t)u, 0u, budget, (uint32_t)(u >> 32)};
}
IBEX_ALWAYS_INLINE double tn_retval(TyRet t) { return u64_to_f64((uint64_t)t.v | (uint64_t)t.pad << 32); }
/* Out of fuel at a call: leave the callee paused at its first instruction. */
static TY_COLD TyRet tn_pause(VmState *vm, CallFrame *nf, uint64_t *nregs, uint32_t fid, const uint64_t *argv, uint32_t argc) {
    for (unsigned r = 0; r < vm->funcs[fid].num_regs; r++) nregs[r] = r < argc && r < vm->funcs[fid].num_params ? argv[r] : ETAG_UNDEFINED;
    vm->fp = nf; vm->cur_ip = vm->funcs[fid].code; vm->paused_regs = nregs; vm->paused_ics = vm->funcs[fid].ics;
    vm->fuel_budget_left = 0u;
    return (TyRet){0u, 2u, 0u, 0u};
}
/* A register of ordinary code as a pair. */
IBEX_ALWAYS_INLINE void tn_load(uint64_t v, uint32_t *r, double *d) {
    *d = 0.0;
    if (!pack_sv_noalloc(v, r)) { *r = SV_DBL; *d = u64_to_f64(v); }
}
/* Ordinary code has built an arguments object of each length in `mask`, so leaving one out changes
   no later lookup. */
static int tn_args_ready(const VmState *vm, uint32_t mask) {
    if (mask && vm->args_cache_epoch != vm->proto_epoch) return 0;
    for (; mask; mask &= mask - 1u) if (!vm->args_shapes[__builtin_ctz(mask)]) return 0;
    return 1;
}
