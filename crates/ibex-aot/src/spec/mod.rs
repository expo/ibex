//! Speculative pure regions for AOT: closed-world inlining with region-local objects.
//!
//! A region entry runs in the prologue of a generic AOT function. It executes the whole call
//! (inlined callees, `new` objects held in a thread-local arena with unboxed fields) without
//! writing the heap, then materializes the result object graph into the nursery. Any guess
//! that fails at run time bails out before anything observable happened, and the generic
//! code re-executes the call from scratch.
//!
//! @ref LLP 0033#1-summary — speculative pure regions

mod region;
mod region_call;
mod model;
mod reuse;
mod local;
mod ty;

use region::{Expect, Gen, MAX_PASSES};
use ibex_bc::ModuleView;
use std::collections::BTreeSet;
use std::fmt::Write;

pub(crate) struct SpecOutput {
    pub code: String,
    pub entries: BTreeSet<u32>,
}

/// Functions worth an entry: their own body allocates or calls.
fn root_candidates(model: &model::Model, view: &ModuleView<'_>, compiled: &[bool]) -> Vec<u32> {
    use crate::analyze::DecodedOp as D;
    const BAD: u16 = ibex_bc::FUNC_FLAG_ASYNC | ibex_bc::FUNC_FLAG_GENERATOR | ibex_bc::FUNC_FLAG_CLASS_CTOR;
    let mut out = Vec::new();
    for (id, fa) in model.analyses.iter().enumerate() {
        let Some(fa) = fa else { continue };
        if id as u32 == view.header.entry_func
            || !compiled.get(id).copied().unwrap_or(false)
            || (fa.meta.flags & BAD) != 0
            || !fa.handlers.is_empty()
            || fa.meta.num_params > 8
            || fa.meta.num_upvalues > 0
        {
            continue;
        }
        // Entries cost a context setup: only a `new` or a loop can be worth it (tiny call-only
        // wrappers are faster as generic code). See the profitability filter in `build`.
        let n = fa.insts.len();
        let busy = fa.insts.iter().enumerate().any(|(i, inst)| {
            matches!(inst.op, D::Construct { .. })
                || crate::analyze::op_normal_succs(inst.op, i, n, &fa.pc_to_idx).into_iter().flatten().any(|j| j <= i)
        });
        if busy {
            out.push(id as u32);
        }
    }
    out
}

fn run_passes(g: &mut Gen<'_>, roots: &[u32]) -> Option<Vec<u32>> {
    let mut root_clones = Vec::new();
    for i in 0..MAX_PASSES {
        root_clones = roots.iter().map(|&r| g.root_clone(r)).collect::<Vec<_>>();
        if g.pass() {
            return Some(root_clones);
        }
        if std::env::var_os("IBEX_SPEC_DEBUG").is_some() {
            eprintln!("spec pass {i} unstable: {}", g.debug_unstable());
        }
    }
    let _ = root_clones;
    None
}

pub(crate) fn build(view: &ModuleView<'_>, prefix: &str, compiled: &[bool], memoize: bool) -> Option<SpecOutput> {
    if std::env::var_os("IBEX_AOT_NO_SPEC").is_some() {
        return None;
    }
    let model = model::Model::build(view);
    let cands = root_candidates(&model, view, compiled);
    let mut local = if memoize { local::candidates(&model, compiled, view.header.entry_func) } else { BTreeSet::new() };
    if cands.is_empty() && local.is_empty() {
        return None;
    }
    // First compile every candidate, then keep the roots that do not bail on their own effects
    // and remove allocations. A read-only loop can also profit when the whole-program
    // tier can validate and reuse the results of a recursive call (LLP 0033 §7).
    let eligible: Vec<u32> = {
        let mut g = Gen::new(&model, view, prefix);
        let clones = run_passes(&mut g, &cands)?;
        let allocs = g.allocating_clones();
        if memoize {
            reuse::select(&mut g);
        }
        cands.iter().zip(&clones)
            .filter(|(_, c)| g.clone_effects[**c as usize] == 0 && (allocs.contains(c) || g.record.contains(c)))
            .map(|(r, _)| *r)
            .collect()
    };
    if eligible.is_empty() && local.is_empty() {
        return None;
    }
    let mut g = Gen::new(&model, view, prefix);
    let clones = run_passes(&mut g, &eligible)?;
    if std::env::var_os("IBEX_SPEC_DEBUG").is_some() {
        for (i, o) in model.objs.iter().enumerate().take(80) {
            let keys: Vec<String> = o.props.iter().map(|(k, v)| format!("{}={v:?}", view.string_to_rust(*k).unwrap_or_default())).collect();
            eprintln!("obj {i} fn={:?}: {}", o.fn_id, keys.join(" "));
        }
        for (i, n) in g.paths.iter().enumerate() {
            eprintln!("path {i}: parent={:?} atom={} ({:?}) aval={:?} expect={:?}", n.parent, n.atom, view.string_to_rust(n.atom), n.aval, n.expect);
        }
    }
    if memoize {
        reuse::select(&mut g);
    }
    let mut code = String::new();
    for r in &eligible { local.remove(r); }
    emit_prelude(&mut code, &g, !local.is_empty());
    if !local.is_empty() { local::emit(&mut code, &model, prefix, &local); }
    for (&r, &cid) in eligible.iter().zip(&clones) {
        emit_entry(&mut code, &g, r, cid);
    }
    Some(SpecOutput { code, entries: eligible.into_iter().chain(local).collect() })
}

/// Generic-prologue hook: try the region before running the generic body.
pub(crate) fn emit_entry_hook(out: &mut String, prefix: &str, fn_id: u32) {
    let _ = writeln!(out, "    if ({prefix}_spec_entry_{fn_id}(vm, fp, out_ret)) return DISPATCH_OK;");
}

pub(crate) fn emit_entry_decls(out: &mut String, prefix: &str, entries: &BTreeSet<u32>) {
    for id in entries {
        let _ = writeln!(out, "static int {prefix}_spec_entry_{id}(VmState *vm, CallFrame *fp, uint64_t *out_ret);");
    }
}

fn emit_entry(out: &mut String, g: &Gen<'_>, fn_id: u32, cid: u32) {
    let p = &g.prefix;
    let sig = &g.clones[cid as usize];
    let mut args = String::new();
    for (i, k) in sig.tys.iter().enumerate() {
        if matches!(k, region::TyKey::Undef) {
            continue;
        }
        if i == 0 {
            args.push_str(", fp->this_val");
        } else {
            let _ = write!(args, ", fp->regs[{}]", i - 1);
        }
    }
    let _ = writeln!(out, "static int {p}_spec_entry_{fn_id}(VmState *vm, CallFrame *fp, uint64_t *out_ret) {{");
    let _ = writeln!(out, "    static uint32_t s_ok, s_bail;");
    let _ = writeln!(out, "#ifdef IBEX_SPEC_TRACE\n    if ((s_ok + s_bail) % 4096u == 4095u) fprintf(stderr, \"entry {fn_id}: ok %u bail %u\\n\", s_ok, s_bail);\n#endif");
    let _ = writeln!(out, "    if (__builtin_expect(s_bail > 64u && s_bail > (s_ok >> 3), 0)) return 0;");
    let _ = writeln!(out, "    if (vm->gc_stress || vm->fuel_budget_left < 2u || vm->aot_depth >= IBEX_AOT_MAX_DEPTH) return 0;");
    let _ = writeln!(out, "    SpecCx cx; if (!spec_cx_init(&cx, vm)) return 0;");
    let _ = writeln!(out, "    uint32_t np0 = vm->nursery_ptr;");
    if g.record.contains(&cid) {
        let _ = writeln!(out, "    SrRun run = {{0}}; const uint64_t roots[] = {{PTAG_OBJECT | (uint64_t)vm->global_obj{args}}};");
        let _ = writeln!(out, "    sr_begin(&cx, &run, {cid}u, roots, sizeof roots / sizeof *roots);");
    }
    // A clone returns numbers and booleans unboxed.
    let store = g.ret_store(cid);
    let (ok, boxed) = match store {
        ty::Store::D => (String::new(), "f64_to_u64(r)"),
        ty::Store::B => (String::new(), "ETAG_BOOL | (uint64_t)(r != 0)"),
        _ => (format!(" && {p}_spec_mat(&cx, r, &r)"), "r"),
    };
    let _ = writeln!(out, "    {} r = 0;", region::ctype(store));
    let _ = writeln!(out, "    if ({p}_sc{cid}(&cx{args}, &r){ok} && {p}_spec_commit(&cx, 0) && spec_fuel_commit(vm, cx.fuel)) {{");
    if g.record.contains(&cid) {
        let _ = writeln!(out, "        sr_commit(&cx);");
    }
    let _ = writeln!(out, "        {p}_spec_commit(&cx, 1); s_ok++; *out_ret = {boxed}; return 1;");
    let _ = writeln!(out, "    }}");
    let _ = writeln!(out, "#ifdef IBEX_SPEC_TRACE\n    if (s_bail == 64u) fprintf(stderr, \"entry {fn_id} disabled: ok %u\\n\", s_ok);\n#endif");
    let _ = writeln!(out, "    vm->nursery_ptr = np0; s_bail++; return 0;");
    let _ = writeln!(out, "}}\n");
}

const PRELUDE: &str = r#"
/* ---- speculative pure regions (ibex-aot spec, LLP 0033) ---- */
#define SPEC_ATAG UINT64_C(0xfff9000000000000)
#define SPEC_IS_ARENA(v) ((((v) >> 47) == UINT64_C(0x1fff2)) & ((v) != ETAG_EMPTY))
#define SPEC_HDR 24u
#define SPEC_NLOG 16u
#define SPEC_ARENA_WORDS 32768u
#ifdef IBEX_SPEC_TRACE
#include <stdio.h>
static uint32_t spec_bails[1u << 20];
static void spec_dump(void) __attribute__((destructor));
static void spec_dump(void) { for (uint32_t i = 0; i < (1u << 20); i++) if (spec_bails[i]) fprintf(stderr, "bail line %u: %u\n", i, spec_bails[i]); }
#define SPEC_BAIL do { spec_bails[__LINE__ & 0xfffffu]++; goto L_bail; } while (0)
#else
#define SPEC_BAIL goto L_bail
#endif
extern uint32_t ibex_spec_lookup(VmState *vm, uint64_t obj, uint32_t mod_str_id, Pic4 *pic, uint32_t own_only, uint64_t *out);
extern Pic4 *ibex_spec_pics(VmState *vm, uint32_t count);
extern uint32_t ibex_spec_refill(VmState *vm, uint32_t used, uint32_t commit);
static _Thread_local uint64_t spec_arena[SPEC_ARENA_WORDS];
/* Heap read memo: 4 entries per site keyed by (region epoch, object). */
typedef struct { uint64_t key, val; } SpecMemo;
static _Thread_local SpecMemo spec_memo[SPEC_NM * 4u];
static _Thread_local uint32_t spec_epoch;
/* Index memo: entries keyed by (region epoch, array) and index, sharing memo site numbers. */
typedef struct { uint64_t key; uint64_t idx; uint64_t val; } SpecIMemo;
static _Thread_local SpecIMemo spec_imemo[SPEC_NM * 4u];
/* Scene snapshots (LLP 0033 §5): heap object -> its snapshot (or itself), keyed by region epoch. */
#define SPEC_NSNAP 1024u
#define SPEC_SNAP_PIC0 (2u * SPEC_NP + SPEC_NI)
/* Snapshots are allocated down from the arena end and never take its lower half. */
#define SPEC_SNAP_RESERVE (SPEC_ARENA_WORDS * 4u)
typedef struct { uint64_t key, val; } SpecSnapE;
static _Thread_local SpecSnapE spec_snaps[SPEC_NSNAP];
static uint32_t spec_snap_off;
typedef struct SpecCx {
#ifdef SPEC_REUSE
    struct SrRun *reuse;
#endif
    VmState *vm; uint8_t *cage; uint8_t *arena; Pic4 *pics; SpecMemo *memo; SpecIMemo *imemo; uint64_t ep;
    uint32_t top, cap, fuel, fuel_cap, depth, gdirty, hset, pad;
    uint64_t hobj[16], hval[16], gval[16];
    uint32_t csv[64], coff[32], csh[32], hsite[16];
    uint64_t pv[SPEC_NP]; uint8_t pok[SPEC_NP + SPEC_NCLONES];
} SpecCx;
static inline int spec_cx_init(SpecCx *cx, VmState *vm) {
#ifdef SPEC_REUSE
    cx->reuse = NULL;
#endif
    cx->vm = vm; cx->cage = vm->cage_base; cx->arena = (uint8_t *)spec_arena;
    if (__builtin_expect(++spec_epoch == 0u, 0)) { memset(spec_memo, 0, sizeof spec_memo); memset(spec_imemo, 0, sizeof spec_imemo); memset(spec_snaps, 0, sizeof spec_snaps); spec_epoch = 1u; }
    cx->memo = spec_memo; cx->imemo = spec_imemo; cx->ep = (uint64_t)spec_epoch << 32;
    cx->pics = ibex_spec_pics(vm, 2u * SPEC_NP + SPEC_NI + SPEC_NSNAPPIC);
    if (!cx->pics) return 0;
    cx->top = 8u; cx->cap = SPEC_ARENA_WORDS * 8u; cx->fuel = 0u; cx->fuel_cap = vm->fuel_budget_left; cx->depth = 0u;
    cx->gdirty = 0u; cx->hset = 0u; memset(cx->csh, 0, sizeof cx->csh);
    memset(cx->pok, 0, sizeof cx->pok);
    return 1;
}
static __attribute__((noinline, cold)) int spec_fuel_more(SpecCx *cx) {
    uint32_t s = ibex_spec_refill(cx->vm, 0u, 0u);
    if (!s || cx->fuel_cap > UINT32_MAX / 2u) return 0;
    cx->fuel_cap += s;
    return 1;
}
static inline int spec_fuel_commit(VmState *vm, uint32_t used) {
    if (__builtin_expect(used < vm->fuel_budget_left, 1)) { vm->fuel_budget_left -= used; return 1; }
    uint32_t left = ibex_spec_refill(vm, used, 1u);
    if (!left) return 0;
    vm->fuel_budget_left = left;
    return 1;
}
static inline uint8_t *spec_p(SpecCx *cx, uint64_t o) { return cx->arena + (o & UINT64_C(0x7fffffffffff)); }
static inline uint64_t spec_ld(SpecCx *cx, uint64_t o, uint32_t i) { uint64_t v; memcpy(&v, spec_p(cx, o) + SPEC_HDR + 8u * i, 8); return v; }
static inline void spec_st(SpecCx *cx, uint64_t o, uint32_t i, uint64_t v) { memcpy(spec_p(cx, o) + SPEC_HDR + 8u * i, &v, 8); }
static inline uint32_t spec_present(SpecCx *cx, uint64_t o) { uint32_t p; memcpy(&p, spec_p(cx, o), 4); return p; }
/* Arena objects copied into locals are frozen (header byte 6); stores into them re-execute. */
static inline void spec_freeze(SpecCx *cx, uint64_t o) { spec_p(cx, o)[6] = 1u; }
static inline int spec_frozen(SpecCx *cx, uint64_t o) { return spec_p(cx, o)[6] != 0u; }
/* Field `fi` of arena object `v` if it has class `cls` and the field is present. */
static inline int spec_vld(SpecCx *cx, uint64_t v, uint32_t cls, uint32_t bit, uint32_t fi, uint64_t *out) {
    const uint8_t *p = spec_p(cx, v); uint64_t h; memcpy(&h, p, 8);
    if ((uint16_t)(h >> 32) != cls || !((uint32_t)h & bit)) return 0;
    memcpy(out, p + SPEC_HDR + 8u * fi, 8); return 1;
}
static inline void spec_mark(SpecCx *cx, uint64_t o, uint32_t bit) {
    uint8_t *p = spec_p(cx, o); uint32_t pr; memcpy(&pr, p, 4); pr |= bit; memcpy(p, &pr, 4);
}
static inline uint64_t spec_new(SpecCx *cx, uint32_t cls, uint32_t nf, uint32_t proto, uint32_t cl) {
    uint32_t sz = SPEC_HDR + 8u * nf;
    if (__builtin_expect(cx->top + sz > cx->cap, 0)) return 0;
    uint32_t off = cx->top; cx->top += sz;
    uint8_t *p = cx->arena + off;
    uint64_t w0 = (uint64_t)(uint16_t)cls << 32, w1 = (uint64_t)proto | ((uint64_t)cl << 32), w2 = 0;
    memcpy(p, &w0, 8); memcpy(p + 8, &w1, 8); memcpy(p + 16, &w2, 8);
    return SPEC_ATAG | off;
}
static inline int spec_num(uint64_t v, double *d) {
    if (__builtin_expect(v < FIRST_TAG_BITS, 1)) { *d = u64_to_f64(v); return 1; }
    if (v == ETAG_UNDEFINED) { *d = NAN; return 1; }
    if (v == ETAG_NULL || v == ETAG_FALSE) { *d = 0.0; return 1; }
    if (v == ETAG_TRUE) { *d = 1.0; return 1; }
    return 0;
}
/* Inline SmallValue unpack including boxed doubles (the AOT preamble outlines those). */
static inline __attribute__((always_inline)) uint64_t spec_unpack(const uint8_t *cage, uint32_t sv) {
    uint32_t tag = sv & STAG_MASK;
    if (tag == STAG_SMI) return f64_to_u64((double)((int32_t)sv >> 3));
    if (tag == STAG_OBJECT) return PTAG_OBJECT | (uint64_t)sv;
    if (tag == STAG_BOXED_DOUBLE) {
        uint64_t u; memcpy(&u, cage + (sv & ~7u) + 8, 8);
        return ((u << 1) > UINT64_C(0xffe0000000000000)) ? CANONICAL_NAN_BITS : u;
    }
    return ibex_aot_ool_unpack_sv(cage, sv);
}
/* A snapshot stands for its heap origin (header offset 16); region objects have none yet. */
static inline uint64_t spec_canon(SpecCx *cx, uint64_t v) {
    if (SPEC_IS_ARENA(v)) { uint32_t og; memcpy(&og, spec_p(cx, v) + 16, 4); if (og) return PTAG_OBJECT | (uint64_t)og; }
    return v;
}
/* Whether `a` and `b` are a snapshot and its heap origin (two snapshots never share one). */
static inline int spec_snap_same(SpecCx *cx, uint64_t a, uint64_t b) {
    return SPEC_IS_ARENA(a) != SPEC_IS_ARENA(b) && spec_canon(cx, a) == spec_canon(cx, b);
}
/* Whether the region's deferred heap writes target heap object `v`. */
static inline int spec_hwritten(SpecCx *cx, uint64_t v) {
    for (uint32_t k = 0; k < 16u; k++) if (((cx->hset >> k) & 1u) && cx->hobj[k] == v) return 1;
    return 0;
}
extern uint32_t ibex_spec_own_count(VmState *vm, uint64_t obj);
static inline int spec_isobj(uint64_t v) { return (v & PTAG_MASK) == PTAG_OBJECT || SPEC_IS_ARENA(v); }
static inline int spec_nullish(uint64_t v) { return v == ETAG_NULL || v == ETAG_UNDEFINED; }
static inline int spec_eqv(uint64_t a, uint64_t b, int loose, int *out) {
    int ka = spec_isobj(a) || spec_nullish(a) || (!loose && (a & ETAG_MASK) == ETAG_BOOL);
    int kb = spec_isobj(b) || spec_nullish(b) || (!loose && (b & ETAG_MASK) == ETAG_BOOL);
    if (!ka || !kb) return 0;
    *out = (a == b) || (loose && spec_nullish(a) && spec_nullish(b));
    return 1;
}
/* Strict equality; strings and bigints bail (compared by contents). */
static inline int spec_seq(uint64_t a, uint64_t b, int *out) {
    if (a < FIRST_TAG_BITS || b < FIRST_TAG_BITS) { *out = (a < FIRST_TAG_BITS && b < FIRST_TAG_BITS) && u64_to_f64(a) == u64_to_f64(b); return 1; }
    if ((a & PTAG_MASK) == PTAG_STRING || (b & PTAG_MASK) == PTAG_STRING || (a & PTAG_MASK) == PTAG_BIGINT || (b & PTAG_MASK) == PTAG_BIGINT) return 0;
    *out = a == b; return 1;
}
static inline double spec_max(double a, double b) { return (a != a || b != b) ? NAN : ((a > b) ? a : ((b > a) ? b : ((a == 0.0 && !signbit(a)) ? a : b))); }
static inline double spec_min(double a, double b) { return (a != a || b != b) ? NAN : ((a < b) ? a : ((b < a) ? b : ((a == 0.0 && signbit(a)) ? a : b))); }
static inline double spec_pow(double x, double y) { return (y != y) ? NAN : ((y == 0.0) ? 1.0 : ((x != x || (fabs(x) == 1.0 && isinf(y))) ? NAN : ((y == 2.0) ? (x * x) : pow(x, y)))); }
static inline uint32_t spec_fid(SpecCx *cx, uint64_t v) {
    if ((v & PTAG_MASK) != PTAG_OBJECT) return UINT32_MAX;
    const uint8_t *o = cx->cage + (uint32_t)v; uint64_t h; memcpy(&h, o, 8);
    if (((uint32_t)h & 0xffu) != CELL_CLOSURE) return UINT32_MAX;
    uint32_t m; memcpy(&m, o + OFF_CL_MOD_ID, 4);
    return m == cx->vm->cur_module_id ? (uint32_t)(h >> 32) : UINT32_MAX;
}
static inline uint32_t spec_bid(SpecCx *cx, uint64_t v) {
    if ((v & PTAG_MASK) != PTAG_OBJECT) return UINT32_MAX;
    uint64_t h; memcpy(&h, cx->cage + (uint32_t)v, 8);
    return ((uint32_t)h & 0xffu) == CELL_NATIVE_FN ? (uint32_t)(h >> 32) : UINT32_MAX;
}
/* 1 found, 2 absent, 0 unsupported (accessor, exotic, unresolved). Never runs JS, never allocates. */
static __attribute__((noinline)) int spec_probe(SpecCx *cx, uint64_t ov, uint32_t atom, Pic4 *pic, uint32_t own_only, uint64_t *out) {
    const uint8_t *cage = cx->cage; const uint8_t *o = cage + (uint32_t)ov; uint64_t hdr; memcpy(&hdr, o, 8);
    if (((uint32_t)hdr & 0xffu) != CELL_OBJECT) return 0;
    uint32_t sh = (uint32_t)(hdr >> 32), ic = ((uint32_t)hdr) >> 16, sv, ov2, ovl;
    for (int k = 0; k < 4; k++) {
        const PicEntry *e = &pic->entries[k];
        if (e->shape_id != sh || sh == 0u) continue;
        uint32_t ke = e->kind_epoch, kd = ke & 0xffu;
        int ep = (ke >> 8) == (cx->vm->proto_epoch & 0x00ffffffu);
        if (kd == PIC_OWN_INLINE && e->slot < ic) { memcpy(&sv, o + 16 + e->slot * 4u, 4); *out = spec_unpack(cage, sv); return 1; }
        if (kd == PIC_OWN_OVERFLOW && e->aux_u32 == ic) {
            memcpy(&ov2, o + 8, 4);
            if (ov2) { memcpy(&ovl, cage + ov2 + 8, 4); if (e->slot < ovl) { memcpy(&sv, cage + ov2 + 16 + e->slot * 4u, 4); *out = spec_unpack(cage, sv); return 1; } }
            break;
        }
        if (kd == PIC_PROTO_INLINE && ep) { memcpy(&sv, cage + e->aux_u32 + 16 + e->slot * 4u, 4); *out = spec_unpack(cage, sv); return 1; }
        if (kd == PIC_PROTO_OVERFLOW && ep) {
            memcpy(&ov2, cage + e->aux_u32 + 8, 4);
            if (ov2) { memcpy(&ovl, cage + ov2 + 8, 4); if (e->slot < ovl) { memcpy(&sv, cage + ov2 + 16 + e->slot * 4u, 4); *out = spec_unpack(cage, sv); return 1; } }
            break;
        }
        if (kd == PIC_ABSENT && (own_only ? e->aux_u32 == 1u : (e->aux_u32 == 0u && ep))) { *out = ETAG_UNDEFINED; return 2; }
        break;
    }
    uint32_t r = ibex_spec_lookup(cx->vm, ov, atom, pic, own_only, out);
    if (r == 2u) *out = ETAG_UNDEFINED;
    return (int)r;
}
extern uint32_t ibex_spec_put_check(VmState *vm, uint64_t obj, uint32_t mod_str_id);
/* Validate and pack deferred write `i` of `obj.atom = v`; nothing is written yet. A missing
 * own property is added only through the add transition the generic PutById site `site`
 * (fn << 8 | ic, 0 = none) already cached, at most one add per object. */
static int spec_put_prep(SpecCx *cx, uint32_t i, uint64_t obj, uint32_t atom, uint64_t v, uint32_t site) {
    VmState *vm = cx->vm; uint8_t *cage = vm->cage_base;
    uint32_t off = (uint32_t)obj, sv; uint64_t h; memcpy(&h, cage + off, 8);
    uint32_t icap = ((uint32_t)h) >> 16, s1 = ibex_spec_put_check(vm, obj, atom), slot;
    cx->csh[i] = 0u;
    if (s1) slot = s1 - 1u;
    else {
        if (!site || ((uint32_t)h & 0xffu) != CELL_OBJECT || (site >> 8) >= vm->num_funcs) return 0;
        for (uint32_t j = 0; j < 32u; j++) if (j != i && cx->csh[j] && cx->coff[j] == off) return 0;
        const Pic4 *pic = &vm->funcs[site >> 8].ics[site & 0xffu]; const PicEntry *e = NULL;
        for (int j = 0; j < 4; j++) if (pic->entries[j].shape_id == (uint32_t)(h >> 32)) { e = &pic->entries[j]; break; }
        if (!e || (e->kind_epoch & 0xffu) != PIC_ADD_INLINE || (e->kind_epoch >> 8) != (vm->proto_epoch & 0x00ffffffu) || e->slot >= icap) return 0;
        slot = e->slot; cx->csh[i] = e->aux_u32;
    }
    if (slot < icap) { cx->coff[i] = off; cx->csv[i] = 16u + slot * 4u; }
    else { uint32_t ov, ovl; memcpy(&ov, cage + off + 8, 4); if (!ov) return 0; memcpy(&ovl, cage + ov + 8, 4); if (slot - icap >= ovl) return 0; cx->coff[i] = ov; cx->csv[i] = 16u + (slot - icap) * 4u; }
    if (!try_pack_sv_fast(vm, cage, v, &sv)) return 0;
    cx->csv[32u + i] = sv;
    return 1;
}
static void spec_put_apply(SpecCx *cx, uint32_t i) {
    uint8_t *cage = cx->vm->cage_base; uint32_t sv = cx->csv[32u + i];
    memcpy(cage + cx->coff[i] + cx->csv[i], &sv, 4);
    check_write_barrier(cx->vm, cage, cx->coff[i], sv);
    if (cx->csh[i]) memcpy(cage + cx->coff[i] + 4, &cx->csh[i], 4);
}
/* Heap property read that may hit any object kind (closures too). */
static inline int spec_get_any(SpecCx *cx, uint64_t ov, uint32_t atom, Pic4 *pic, uint64_t *out) {
    if ((ov & PTAG_MASK) != PTAG_OBJECT) return 0;
    return spec_probe(cx, ov, atom, pic, 0u, out) != 0;
}
/* Property of an ordinary object, closure or native function, by data properties only. */
static int spec_get_path(SpecCx *cx, uint64_t ov, uint32_t atom, Pic4 *pic, int implicit, uint64_t *out) {
    if ((ov & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *o = cx->cage + (uint32_t)ov; uint32_t meta; memcpy(&meta, o, 4);
    uint32_t kind = meta & 0xffu;
    if (kind == CELL_OBJECT) return spec_probe(cx, ov, atom, &pic[0], 0u, out);
    if (kind != CELL_CLOSURE && kind != CELL_NATIVE_FN) return 0;
    uint32_t proto, props; memcpy(&proto, o + 8, 4); memcpy(&props, o + 16, 4);
    if (props) { int r = spec_probe(cx, PTAG_OBJECT | (uint64_t)props, atom, &pic[0], 1u, out); if (r != 2) return r; }
    if (implicit) return 0;
    if (!proto) { *out = ETAG_UNDEFINED; return 2; }
    return spec_probe(cx, PTAG_OBJECT | (uint64_t)proto, atom, &pic[1], 0u, out);
}
/* `ov[kd]` for a dense array element; other cases go through the generic read-only helper. */
static inline __attribute__((always_inline)) int spec_get_idx(SpecCx *cx, uint64_t ov, double kd, uint64_t *out) {
    if ((ov & PTAG_MASK) == PTAG_OBJECT && kd >= 0.0 && kd < 4294967295.0) {
        const uint8_t *o = cx->cage + (uint32_t)ov; uint32_t m, len, st, idx = (uint32_t)kd;
        memcpy(&m, o, 4); memcpy(&len, o + 4, 4); memcpy(&st, o + 12, 4);
        if ((m & 0xffu) == CELL_ARRAY && (double)idx == kd && idx < len && st && (uint16_t)(m >> 16) != 0u) {
            uint32_t sl, sv; memcpy(&sl, cx->cage + st + 8, 4);
            if (idx < sl) { memcpy(&sv, cx->cage + st + 16 + (size_t)idx * 4u, 4); if (sv != SV_EMPTY) { *out = spec_unpack(cx->cage, sv); return 1; } }
        }
    }
    return ibex_aot_compact_get_by_val(cx->vm, cx->cage, ov, f64_to_u64(kd), out);
}
static inline uint32_t spec_cls(SpecCx *cx, uint64_t o) { uint16_t c; memcpy(&c, spec_p(cx, o) + 4, 2); return c; }
static inline int spec_length(SpecCx *cx, uint64_t v, double *out) {
    if ((v & PTAG_MASK) != PTAG_OBJECT) return 0;
    uint64_t h; memcpy(&h, cx->cage + (uint32_t)v, 8);
    if (((uint32_t)h & 0xffu) == CELL_ARRAY) { *out = (double)(uint32_t)(h >> 32); return 1; }
    uint64_t r;
    if (!ibex_aot_get_length(cx->vm, cx->cage, v, &r) || r >= FIRST_TAG_BITS) return 0;
    *out = u64_to_f64(r); return 1;
}
/* All four entries of a site PIC, out of line; then a full lookup that fills the PIC. */
static __attribute__((noinline)) int spec_get_site_slow(SpecCx *cx, uint64_t ov, uint32_t atom, Pic4 *pic, uint64_t *out) {
    if ((ov & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *o = cx->cage + (uint32_t)ov; uint64_t hdr; memcpy(&hdr, o, 8);
    if (((uint32_t)hdr & 0xffu) == CELL_OBJECT) {
        uint32_t sh = (uint32_t)(hdr >> 32), icap = ((uint32_t)hdr) >> 16;
        for (int k = 0; k < 4; k++) {
            const PicEntry *e = &pic->entries[k];
            if (e->shape_id != sh) continue;
            uint32_t ke = e->kind_epoch, kd = ke & 0xffu, sv;
            if (kd == PIC_OWN_INLINE && e->slot < icap) { memcpy(&sv, o + 16 + e->slot * 4u, 4); *out = spec_unpack(cx->cage, sv); return 1; }
            if (kd == PIC_PROTO_INLINE && (ke >> 8) == (cx->vm->proto_epoch & 0x00ffffffu)) { memcpy(&sv, cx->cage + e->aux_u32 + 16 + e->slot * 4u, 4); *out = spec_unpack(cx->cage, sv); return 1; }
            if (kd == PIC_OWN_OVERFLOW && e->aux_u32 == icap) {
                uint32_t ov2, ovl; memcpy(&ov2, o + 8, 4);
                if (ov2) { memcpy(&ovl, cx->cage + ov2 + 8, 4); if (e->slot < ovl) { memcpy(&sv, cx->cage + ov2 + 16 + e->slot * 4u, 4); *out = spec_unpack(cx->cage, sv); return 1; } }
            }
            break;
        }
    }
    return spec_probe(cx, ov, atom, pic, 0u, out) != 0;
}
/* Monomorphic own-slot hit inline; everything else out of line (keeps region code small). */
static inline __attribute__((always_inline)) int spec_get_site(SpecCx *cx, uint64_t ov, uint32_t atom, Pic4 *pic, uint64_t *out) {
    if (__builtin_expect((ov & PTAG_MASK) == PTAG_OBJECT, 1)) {
        const uint8_t *o = cx->cage + (uint32_t)ov; uint64_t hdr; memcpy(&hdr, o, 8);
        const PicEntry *e = &pic->entries[0];
        if (__builtin_expect(((uint32_t)hdr & 0xffu) == CELL_OBJECT && e->shape_id == (uint32_t)(hdr >> 32)
                && e->kind_epoch == PIC_OWN_INLINE && e->slot < (((uint32_t)hdr) >> 16), 1)) {
            uint32_t sv; memcpy(&sv, o + 16 + e->slot * 4u, 4);
            *out = spec_unpack(cx->cage, sv);
            return 1;
        }
    }
    return spec_get_site_slow(cx, ov, atom, pic, out);
}
/* Whether heap value `v` is an ordinary object whose prototype is `proto`. */
static inline int spec_is_inst(SpecCx *cx, uint64_t v, uint64_t proto) {
    if ((v & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *o = cx->cage + (uint32_t)v; uint32_t m, p; memcpy(&m, o, 4); memcpy(&p, o + 12, 4);
    return (m & 0xffu) == CELL_OBJECT && (PTAG_OBJECT | (uint64_t)p) == proto;
}
"#;
const CALLS: &str = r#"
/* Function id of method `atom` of heap object `ov`, memoized per site and receiver. */
static inline __attribute__((always_inline)) int spec_fid_memo(SpecCx *cx, uint64_t ov, uint32_t atom, Pic4 *pic, uint32_t site, uint64_t *out) {
    SpecMemo *m = &cx->memo[site * 4u + (((uint32_t)ov >> 3) & 3u)];
    uint64_t key = cx->ep | (uint32_t)ov;
    int obj = (ov & PTAG_MASK) == PTAG_OBJECT;
    if (__builtin_expect(obj && m->key == key, 1)) { *out = m->val; return 1; }
    uint64_t fn;
    if (!sr_site(cx, ov, atom, pic, &fn)) return 0;
    *out = spec_fid(cx, fn);
    if (obj) { m->key = key; m->val = *out; }
    return 1;
}
/* `spec_get_idx`, memoized per site for heap arrays (the heap does not change in a region). */
static inline __attribute__((always_inline)) int spec_get_idx_memo(SpecCx *cx, uint64_t ov, double kd, uint32_t site, uint64_t *out) {
    int ok = (ov & PTAG_MASK) == PTAG_OBJECT && kd >= 0.0 && kd < 4294967295.0 && (double)(uint32_t)kd == kd;
    uint64_t idx = ok ? (uint64_t)(uint32_t)kd : 0u;
    SpecIMemo *m = &cx->imemo[site * 4u + ((uint32_t)idx & 3u)];
    uint64_t key = cx->ep | (uint32_t)ov;
    if (__builtin_expect(ok && m->key == key && m->idx == idx, 1)) { *out = m->val; return 1; }
    if (!sr_element(cx, ov, kd, out)) return 0;
    if (ok) { m->key = key; m->idx = idx; m->val = *out; }
    return 1;
}
/* Misses are rare (one per site and object per invocation); out of line they keep region code small. */
static __attribute__((noinline)) int spec_get_memo_miss(SpecCx *cx, uint64_t ov, uint32_t atom, Pic4 *pic, SpecMemo *m, uint64_t key, uint64_t *out) {
    if (!sr_site(cx, ov, atom, pic, out)) return 0;
    if ((ov & PTAG_MASK) == PTAG_OBJECT) { m->key = key; m->val = *out; }
    return 1;
}
/* `spec_get_site`, memoized per site: the heap does not change while a region runs. */
static inline __attribute__((always_inline)) int spec_get_memo(SpecCx *cx, uint64_t ov, uint32_t atom, Pic4 *pic, uint32_t site, uint64_t *out) {
    SpecMemo *m = &cx->memo[site * 4u + (((uint32_t)ov >> 3) & 3u)];
    uint64_t key = cx->ep | (uint32_t)ov;
    if (__builtin_expect((ov & PTAG_MASK) == PTAG_OBJECT && m->key == key, 1)) { *out = m->val; return 1; }
    return spec_get_memo_miss(cx, ov, atom, pic, m, key, out);
}
"#;

fn emit_prelude(out: &mut String, g: &Gen<'_>, local: bool) {
    let p = &g.prefix;
    let np = g.paths.len().max(1);
    let _ = writeln!(out, "#define SPEC_NCLONES {}u", g.clones.len());
    let _ = writeln!(out, "#define SPEC_NP {np}u\n#define SPEC_NM {}u\n#define SPEC_NI {}u\n#define SPEC_NSNAPPIC {}u", g.memos.max(1), g.imports.max(1), g.snap_pics());
    if local || !g.cached.is_empty() {
        out.push_str("#define SPEC_REUSE 1\n");
    }
    out.push_str(PRELUDE);
    if local || !g.cached.is_empty() {
        out.push_str(include_str!("reuse.c"));
    } else {
        out.push_str(r#"
#define sr_site spec_get_site
#define sr_element spec_get_idx
#define sr_size spec_length
#define sr_own spec_probe
#define sr_properties(cx, v) ibex_spec_own_count((cx)->vm, v)
#define sr_path spec_get_path
"#);
    }
    out.push_str(CALLS);
    for (c, cls) in g.classes.iter().enumerate() {
        let _ = writeln!(out, "#define {p}_SPEC_NF{c} {}u", cls.fields.len().max(1));
    }
    let n = g.sites.len().max(1);
    let fns: Vec<String> = g.sites.iter().map(|s| s.0.to_string()).collect();
    let ics: Vec<String> = g.sites.iter().map(|s| s.1.to_string()).collect();
    let fis: Vec<String> = g.sites.iter().map(|s| s.2.to_string()).collect();
    let cls: Vec<String> = g.sites.iter().map(|s| s.3.to_string()).collect();
    let or0 = |v: Vec<String>| if v.is_empty() { "0".to_string() } else { v.join(",") };
    let _ = writeln!(out, "static const uint32_t {p}_spec_site_fn[{n}] = {{{}}};", or0(fns));
    let _ = writeln!(out, "static const uint8_t {p}_spec_site_ic[{n}] = {{{}}};", or0(ics));
    let _ = writeln!(out, "static const uint8_t {p}_spec_site_fi[{n}] = {{{}}};", or0(fis));
    let _ = writeln!(out, "static const uint16_t {p}_spec_site_cls[{n}] = {{{}}};", or0(cls));
    let _ = writeln!(out, "#define {p}_SPEC_NSITES {}u", g.sites.len());
    emit_materialize(out, p);
    emit_commit(out, g);
    for i in 0..g.paths.len() {
        let _ = writeln!(out, "static int {p}_sp{i}(SpecCx *cx, uint64_t *out);");
    }
    for &ca in &g.vget_atoms {
        let _ = writeln!(out, "static __attribute__((noinline)) int {p}_vget{ca}(SpecCx *cx, uint64_t v, uint32_t atom, Pic4 *pic, uint64_t *out);");
    }
    g.emit_snaps(out);
    for (i, cid) in g.clones.iter().enumerate() {
        let _ = cid;
        let decl = g.clone_bodies[i].lines().next().unwrap_or("").trim_end_matches(" {").to_string();
        let _ = writeln!(out, "{decl};");
    }
    for (i, node) in g.paths.iter().enumerate() {
        let _ = writeln!(out, "static __attribute__((noinline)) int {p}_sp{i}(SpecCx *cx, uint64_t *out) {{");
        let _ = writeln!(out, "    uint64_t par, v;");
        match node.parent {
            None => {
                let _ = writeln!(out, "    par = PTAG_OBJECT | (uint64_t)cx->vm->global_obj;");
            }
            Some(q) => {
                let _ = writeln!(out, "    if (cx->pok[{q}]) par = cx->pv[{q}]; else if (!{p}_sp{q}(cx, &par)) return 0;");
            }
        }
        let need = if node.parent.is_none() { "!= 1" } else { "== 0" };
        let _ = writeln!(
            out,
            "    if (sr_path(cx, par, {}u, &cx->pics[{}], {}, &v) {need}) return 0;",
            node.atom,
            2 * i,
            u8::from(node.implicit)
        );
        // Deferred writes of this region shadow the heap.
        if let Some(k) = g.gshadow.iter().position(|s| s.0 == i as u32) {
            let _ = writeln!(out, "    if (cx->gdirty & {}u) v = cx->gval[{k}];", 1u32 << k);
        }
        let ca = g.model.canon(node.atom);
        if let Some(k) = g.hshadow.iter().position(|s| s.0 == ca) {
            let _ = writeln!(out, "    if ((cx->hset & {}u) && cx->hobj[{k}] == par) v = cx->hval[{k}];", 1u32 << k);
        }
        match node.expect {
            Expect::Fn(f) => {
                let _ = writeln!(out, "    if (spec_fid(cx, v) != {f}u) return 0;");
            }
            Expect::Native(b) => {
                let _ = writeln!(out, "    if (spec_bid(cx, v) != {b}u) return 0;");
            }
            Expect::Any => {}
        }
        let _ = writeln!(out, "    cx->pv[{i}] = v; cx->pok[{i}] = 1; *out = v; return 1;\n}}");
    }
    for &ca in &g.vget_atoms {
        let _ = writeln!(out, "static __attribute__((noinline)) int {p}_vget{ca}(SpecCx *cx, uint64_t v, uint32_t atom, Pic4 *pic, uint64_t *out) {{");
        let _ = writeln!(out, "    if (!SPEC_IS_ARENA(v)) return sr_site(cx, v, atom, pic, out);");
        let _ = writeln!(out, "    switch (spec_cls(cx, v)) {{");
        for cls in 0..g.classes.len() as u32 {
            let Some(pn) = g.proto_path(cls, ca) else { continue };
            let _ = write!(out, "    case {cls}u:");
            if let Some(fi) = g.field_of(cls, ca) {
                let _ = write!(out, " if (spec_present(cx, v) & {}u) {{ *out = spec_ld(cx, v, {fi}u); return 1; }}", 1u64 << fi);
            }
            let _ = writeln!(out, " if (cx->pok[{pn}]) {{ *out = cx->pv[{pn}]; return 1; }} return {p}_sp{pn}(cx, out);");
        }
        let _ = writeln!(out, "    default: return 0;\n    }}\n}}");
    }
    for i in 0..g.clone_bodies.len() {
        reuse::emit(out, g, i as u32);
    }
}

/// Deferred writes: `prep` validates and packs every write (may bail), `apply` cannot fail.
fn emit_commit(out: &mut String, g: &Gen<'_>) {
    let p = &g.prefix;
    let _ = writeln!(out, "static int {p}_spec_commit(SpecCx *cx, int apply) {{");
    let _ = writeln!(out, "    uint64_t gl = PTAG_OBJECT | (uint64_t)cx->vm->global_obj; (void)gl;");
    for (k, (_, atom)) in g.gshadow.iter().enumerate() {
        let _ = writeln!(
            out,
            "    if (cx->gdirty & {}u) {{ if (apply) spec_put_apply(cx, {k}u); else if (!spec_put_prep(cx, {k}u, gl, {atom}u, cx->gval[{k}], 0u)) return 0; }}",
            1u32 << k
        );
    }
    for (k, (_, atom)) in g.hshadow.iter().enumerate() {
        let i = 16 + k;
        let _ = writeln!(
            out,
            "    if (cx->hset & {}u) {{ if (apply) spec_put_apply(cx, {i}u); else if (!spec_put_prep(cx, {i}u, cx->hobj[{k}], {atom}u, cx->hval[{k}], cx->hsite[{k}])) return 0; }}",
            1u32 << k
        );
    }
    let _ = writeln!(out, "    return 1;\n}}");
}

fn emit_materialize(out: &mut String, p: &str) {
    let _ = writeln!(
        out,
        r#"/* Copy a region object graph into the nursery, replaying the add transitions recorded by
 * the generic code's own PutById ICs so the result has exactly the generic hidden class. */
static int {p}_spec_mat(SpecCx *cx, uint64_t v, uint64_t *out) {{
    if (!SPEC_IS_ARENA(v)) {{ *out = v; return 1; }}
    VmState *vm = cx->vm; uint8_t *cage = vm->cage_base; uint8_t *a = spec_p(cx, v);
    uint32_t done; memcpy(&done, a + 16, 4);
    if (done) {{ *out = PTAG_OBJECT | (uint64_t)done; return 1; }}
    uint32_t proto, cl; memcpy(&proto, a + 8, 4); memcpy(&cl, a + 12, 4);
    uint64_t cw0; memcpy(&cw0, cage + cl, 8);
    if (((uint32_t)cw0 & 0xffu) != CELL_CLOSURE) return 0;
    uint32_t ish, cfid = (uint32_t)(cw0 >> 32); memcpy(&ish, cage + cl + OFF_CL_INSTANCE_SHAPE, 4);
    if (ish == 0u || cfid >= vm->num_funcs) return 0;
    uint32_t icap = vm->funcs[cfid].ctor_inline_cap;
    if (icap == 0u || icap > 32u || (icap & 1u) != 0u) icap = 12u;
    uint32_t size = 16u + icap * 4u;
    if (vm->gc_stress || vm->nursery_ptr > vm->nursery_end || size > vm->nursery_end - vm->nursery_ptr) return 0;
    uint32_t off = vm->nursery_ptr; vm->nursery_ptr += size;
    uint8_t *inst = cage + off;
    uint64_t iw0 = (uint64_t)(CELL_OBJECT | (icap << 16)) | ((uint64_t)ish << 32), iw1 = ((uint64_t)proto) << 32;
    memcpy(inst, &iw0, 8); memcpy(inst + 8u, &iw1, 8); init_empty_obj_slots(inst, icap);
    memcpy(a + 16, &off, 4);
    /* Replay the adds in the only order the generic add transitions allow; bail if two
     * present fields could come next (the order would be a guess). */
    uint32_t sh = ish, left; uint16_t cls; memcpy(&left, a, 4); memcpy(&cls, a + 4, 2);
    while (left) {{
        const PicEntry *e = NULL; uint32_t efi = 0u;
        for (uint32_t s = 0; s < {p}_SPEC_NSITES; s++) {{
            uint32_t fi = {p}_spec_site_fi[s];
            if ({p}_spec_site_cls[s] != cls || !(left & (1u << fi))) continue;
            const Pic4 *pic = &vm->funcs[{p}_spec_site_fn[s]].ics[{p}_spec_site_ic[s]];
            for (int j = 0; j < 4; j++) {{
                const PicEntry *c = &pic->entries[j];
                if (c->shape_id != sh || (c->kind_epoch & 0xffu) != PIC_ADD_INLINE || (c->kind_epoch >> 8) != (vm->proto_epoch & 0x00ffffffu)) continue;
                if (e && (efi != fi || c->aux_u32 != e->aux_u32)) return 0;
                e = c; efi = fi;
            }}
        }}
        if (!e || e->slot >= icap) return 0;
        uint64_t fv = spec_ld(cx, v, efi);
        if (!{p}_spec_mat(cx, fv, &fv)) return 0;
        uint32_t sv;
        if (!try_pack_sv_fast(vm, cage, fv, &sv)) return 0;
        memcpy(inst + 16u + (size_t)e->slot * 4u, &sv, 4);
        check_write_barrier(vm, cage, off, sv);
        sh = e->aux_u32; memcpy(inst + 4, &sh, 4);
        left &= ~(1u << efi);
    }}
    *out = PTAG_OBJECT | (uint64_t)off;
    return 1;
}}"#
    );
}
