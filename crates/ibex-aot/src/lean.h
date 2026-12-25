/* Runtime half of the compact calling convention (`lean.rs`).
 * Values are 32-bit SmallValues in C locals. SV_EMPTY as a result means an exception: the slot value
 * never leaves a finished literal or constructor. Values live across a call sit in a root slot. */
#if defined(__APPLE__) || defined(__linux__)
#include <pthread.h>
#endif
#define LN_NI static __attribute__((noinline))
#define LN_IN static __attribute__((always_inline)) inline
/* A leaf without effects, which keeps the registers of its callers. Without optimization its frame can need
 * a stack probe, which clobbers one of them. */
#if defined(__aarch64__) && defined(__OPTIMIZE__) && __has_attribute(preserve_most)
#define LN_KEEP __attribute__((preserve_most))
#else
#define LN_KEEP
#endif
#define LN_COLD static __attribute__((noinline, cold)) LN_KEEP
#define LN_COLD_NI static __attribute__((noinline, cold))
#define LN_LEAF static __attribute__((noinline, pure)) LN_KEEP
#define LN_LEAF_STORE static __attribute__((noinline)) LN_KEEP
/* The state of the VM and its cage stay in two registers that nothing else in this unit uses, so no call passes them.
 * Without such registers a variable holds the state: only one VM ever runs this unit. */
#ifdef LN_REGS
LN_IN VmState *ln_vm(void) { register VmState *p __asm__("x28"); __asm__("" : "=r"(p)); return p; }
LN_IN uint8_t *ln_cage(void) { register uint8_t *p __asm__("x27"); __asm__("" : "=r"(p)); return p; }
#define LN_CAGE ln_cage()
#else
static VmState *ln_state;
LN_IN VmState *ln_vm(void) { return ln_state; }
#define LN_CAGE vm->cage_base
#endif
#define LN_VM VmState *vm = ln_vm(); uint8_t *cage = LN_CAGE
#define LIKELY(x) __builtin_expect(!!(x), 1)
#define UNLIKELY(x) __builtin_expect(!!(x), 0)

/* Distinct struct types let clang keep header checks and root slots across field stores. So LH only
 * reaches the header at the start of a cell, LF only the fields behind it, and LW two fields at once. */
typedef struct LRoot { uint32_t v; } LRoot;
typedef struct LField { uint32_t v; } LField;
typedef struct LHead { uint64_t v; } LHead;
typedef struct { uint64_t v; } __attribute__((may_alias)) LWide;
/* The sum in `o` has 64 bits, so an offset can become a part of the instruction. */
#define LN_CELL(o) (cage + (UINT64_C(0) + o))
#define LH(o) (((LHead *)LN_CELL(o))->v)
#define LF(o) (((LField *)LN_CELL(o))->v)
#define LW(o) (((LWide *)LN_CELL(o))->v)
/* What a closure has captured, and where an array of variables keeps them: fixed once a function can read it. */
typedef struct LConst { uint32_t v; } LConst;
#define LC(o) (((LConst *)LN_CELL(o))->v)
/* The address of an object with several fields in use. The compiler must not split the sum again, which would cost
 * an addition for each of them. */
LN_IN uint8_t *ln_cell(uint8_t *cage, uint32_t o) { uint8_t *p = cage + o; __asm__("" : "+r"(p)); return p; }
#define LN_AT(cell, off) (((LField *)((cell) + (off)))->v)
#define TAG(v) ((v) & 7u)
/* Kind, inline capacity and shape, without the flag byte. */
#define LMASK UINT64_C(0xffffffffffff00ff)
/* A key that nothing has, and one of a call site that knows a receiver by its address. */
#define LN_NO_KEY (UINT64_C(0xfffffffe) << 32)
#define LN_SELF (UINT64_C(0xfffffffd) << 32)

#define SMI(i) (((uint32_t)(i) << 3) | STAG_SMI)
/* What a site has learned about receivers with `key`. What depends on a prototype or on an old object staying
 * where it is joins the list `ln_held` through `link`, and `ln_flush` makes it forget. The shared tables answer
 * `left` more times before the site asks `ln_turn`. */
typedef struct LGuard { uint64_t key; struct LGuard *link; uint32_t left, seen; } LGuard;
static LGuard ln_last, *ln_held = &ln_last;
LN_IN void ln_hold(LGuard *g) { if (g->link == NULL) { g->link = ln_held; ln_held = g; } }
/* A count of the receivers of a site: `last` leads by `votes`, with `poll` visits to go. The next one starts `wait`
 * visits later. */
typedef struct { uint64_t last; uint32_t wait; int16_t votes; uint16_t poll; } LVote;
/* Whether the site should know `key` by itself from now on. It does when most of 64 visits had that key. With many
 * it knows none, and the tables answer without a jump that depends on which one comes. */
LN_LEAF_STORE int ln_turn(LGuard *g, LVote *t, uint64_t key) {
    if (t->poll == 0) {
        if (g->key == 0) { g->left = 16; return 1; }
        t->poll = 64; t->votes = 0; g->key = LN_NO_KEY;
    }
    if (t->votes == 0) t->last = key;
    t->votes += t->last == key ? 1 : -1;
    int most = t->votes >= 40;
    g->left = 0;
    if (--t->poll != 0) return 0;
    if (most && t->last != key) { t->poll = 1; return 0; }
    g->left = t->wait = t->wait < 1u << 14 ? t->wait * 4u + 256u : t->wait;
    return most;
}
/* Whether to learn from this visit, which the tables have answered. */
LN_IN int ln_learns(LGuard *g, LVote *t, uint64_t key) {
    if (LIKELY(g->left != 0)) { g->left--; return 0; }
    return ln_turn(g, t, key);
}
/* One access site: the offset of an own slot, or 0 and the value itself, from a prototype or for an absent
 * property. `next` is the shape after an adding store, and `native` one with a builtin as its getter that this site
 * has called. */
typedef struct { LGuard g; uint32_t off, val, next, native, atom; uint16_t fn, ic; LVote vote; } LSite;
/* The same for all sites, by the shape of the receiver and the name. With `LN_FAR` the slot is in the overflow
 * storage. What needs more than that is in `ln_rare`: `kind` is a PIC kind and `base` the object with the slot. `get` is
 * the getter that a prototype has, or 0 when it can still move, and `fn` its code when `ln_quickly` finds that.
 * Shapes that do not settle a lookup stay out: dictionaries change in place, and all iterators share one. */
#define LN_FAR 0x80000000u
typedef struct { uint64_t tag; uint32_t off, val; } LProp;
typedef struct { uint64_t tag; uint32_t off, next; } LPut;
typedef uint32_t (*LFn)(LRoot *S, uint32_t cl, uint32_t tv, uint32_t a0, uint32_t a1, uint32_t a2, uint32_t a3);
typedef struct { uint64_t tag; uint32_t off, base, kind, get; LFn fn; } LRare;
extern uint32_t ibex_aot_ambiguous_shape(VmState *vm, uint32_t shape);
extern uint32_t ibex_aot_ty_layout(VmState *vm, uint32_t shape, const uint16_t *sids, uint32_t n, uint8_t *out);
enum { LN_PROPS = 4096, LN_PUTS = 1024, LN_RARE = 1024, LN_LOG = 1024 };
static LProp ln_props[LN_PROPS];
static LPut ln_puts[LN_PUTS];
static LRare ln_rare[LN_RARE];
/* Which of those entries to forget: the last ones, or all when there were more. */
static uint16_t ln_log[LN_LOG];
static uint32_t ln_logged;
LN_IN void ln_note(size_t at) { if (ln_logged < LN_LOG) ln_log[ln_logged] = (uint16_t)at; ln_logged++; }
static void ln_forget(uint32_t at) {
    if (at < LN_PROPS) { if (ln_props[at].off == 0) ln_props[at].tag = 0; }
    else if (at < LN_PROPS + LN_PUTS) { if (ln_puts[at - LN_PROPS].next != 0) ln_puts[at - LN_PROPS].tag = 0; }
    else ln_rare[at - LN_PROPS - LN_PUTS].tag = 0;
}
LN_NI void ln_forget_forms(void);
/* How many times that has happened. */
static uint32_t ln_age;
/* A prototype has changed, or the collector has moved old objects. */
static void ln_flush(void) {
    LGuard *g = ln_held;
    ln_age++;
    ln_forget_forms();
    uint32_t n = ln_logged;
    ln_held = &ln_last; ln_logged = 0;
    while (g != &ln_last) { LGuard *next = g->link; g->key = 0; g->left = 0; g->link = NULL; g = next; }
    if (n > LN_LOG) for (n = 0; n < LN_PROPS + LN_PUTS + LN_RARE; n++) ln_forget(n);
    else while (n != 0) ln_forget(ln_log[--n]);
}
/* What owns the root area. The runtime calls `flush`. */
static const struct { void (*flush)(void); } ln_unit = { ln_flush };
/* `flat` is 1 when all calls can pass the further arguments on the stack. Above that bit it holds the place in
 * `ln_passes` of a function that only passes on a value: what it has, or the property `key` of that. */
typedef struct { LFn fn; uint16_t params, flags, rest, flat; } LEntry;
enum { LN_THIS = 1, LN_ARGUMENT, LN_CAPTURED, LN_VARIABLE };
typedef struct { uint8_t what, upval; uint16_t at; } LSource;
typedef struct { LSource of, key; } LPass;
static const LPass ln_passes[];
static const LEntry ln_tab[LN_FUNCS];
static const LFn ln_quick[LN_FUNCS];

LN_COLD uint32_t ln_box_slow(double d) { LN_VM; uint32_t v = ibex_slow_box_double(vm, d); return vm->status == DISPATCH_OK ? v : SV_EMPTY; }
/* Pack a result. Only a number can collect, and nothing else is in flight then. */
LN_IN uint32_t ln_pack(VmState *vm, uint64_t v) {
    uint32_t sv;
    if (LIKELY(try_pack_sv_fast(vm, LN_CAGE, v, &sv))) return sv;
    return ln_box_slow(u64_to_f64(v));
}
LN_IN uint32_t ln_ret(VmState *vm, uint64_t v) {
    if (UNLIKELY(vm->status != DISPATCH_OK)) return SV_EMPTY;
    return ln_pack(vm, v);
}
#define UNP(v) unpack_sv(LN_CAGE, (v))
#define ENTER() (vm->lean_sp = &top->v)
/* A position follows the current closure root. An entry instead names the physical frame.
 * `compact_frames` reads both. The collector skips marks and updates the closure. */
#define LN_MARK(n, entry) (((n) * 2u + (entry) + 32u) << 3 | STAG_IMMEDIATE)
/* Store a mark without letting the C compiler merge adjacent marks into 64-bit constant-pool loads hoisted out of loops. */
LN_IN uint32_t ln_mark_val(uint32_t m) { __asm__("" : "+r"(m)); return m; }
#define LN_PUT_MARK(slot, pos) ((slot).v = ln_mark_val(LN_MARK((pos), 0u)))

LN_COLD uint32_t ln_overflow(LRoot *top) { LN_VM; ENTER(); (void)ibex_slow_stack_overflow(vm); return SV_EMPTY; }
#define LN_STACK_FULL(S) UNLIKELY(((uintptr_t)__builtin_frame_address(0) < vm->lean_limit) | (&(S)->v > vm->lean_end))

LN_IN Pic4 *ln_pic(VmState *vm, const LSite *c) {
    if (UNLIKELY(vm->funcs[c->fn].code == NULL)) (void)ibex_slow_verify_fn(vm, c->fn);
    return &vm->funcs[c->fn].ics[c->ic];
}
LN_IN const PicEntry *ln_entry(const Pic4 *pic, uint32_t shape) {
    for (int i = 0; i < 4; i++) if (pic->entries[i].shape_id == shape) return &pic->entries[i];
    return NULL;
}
LN_IN int ln_young(const VmState *vm, uint32_t o) { return o - vm->nursery_start < vm->nursery_size; }
/* The shared entry of a receiver. Unmodified strings, arrays, functions and collections have one key per kind.
 * The runtime does not cache what an object has without a slot, such as the `name` of a function. */
LN_IN uint64_t ln_key(const VmState *vm, uint32_t o) {
    const uint8_t *cage = LN_CAGE;
    uint32_t shape = 0;
    if (LIKELY(TAG(o) == 0)) {
        uint64_t h = LH(o);
        if (LIKELY((uint8_t)h == CELL_OBJECT)) return h & LMASK;
        switch ((uint8_t)h) {
        case CELL_ARRAY: if (LF(o + OFF_ARR_PROPS) == 0 && LF(o + OFF_ARR_PROTO) == vm->array_proto) shape = SYNTH_SHAPE_ARRAY; break;
        case CELL_CLOSURE:
            /* Async functions and generators have another prototype. */
            if (LF(o + OFF_CL_MOD_ID) != vm->cur_module_id || (vm->funcs[h >> 32].flags & 12u) != 0) break;
            /* fall through */
        case CELL_NATIVE_FN: {
            /* The shape of the own properties, with a mark. With another prototype only those count. */
            uint32_t props = LF(o + OFF_NF_PROPS), own = props != 0 ? (uint32_t)(LH(props) >> 32) : 0, usual = LF(o + OFF_NF_PROTO) == vm->function_proto;
            if (own < 0x20000000u && (usual || own != 0)) shape = props == 0 ? SYNTH_SHAPE_FUNCTION : own | (usual ? 0x40000000u : 0x60000000u);
            break;
        }
        case CELL_TYPED_ARRAY:
            /* A length tells that the buffer is live. */
            if (h >> 32 != 0 && !(h & (FLAG_TA_AUTO_LEN | FLAG_TA_CUSTOM_PROTO)) && LF(o + OFF_TA_PROPS) == 0 && !(LH(LF(o + OFF_TA_BUFFER)) & FLAG_AB_RESIZABLE)) shape = SYNTH_SHAPE_TYPED_ARRAY;
            break;
        case CELL_ARRAY_BUFFER: if (!(h & FLAG_AB_SHARED) && LF(o + OFF_AB_PROPS) == 0 && LF(o + OFF_AB_PROTO) == vm->array_buffer_proto) shape = SYNTH_SHAPE_ARRAY_BUFFER; break;
        case CELL_MAP: case CELL_SET: {
            /* With the prototype of a class, the shape that the runtime makes of it. */
            uint32_t proto = LF(o + 8u), set = (uint8_t)h == CELL_SET;
            if (LF(o + 16u) != 0 || proto == 0) break;
            if (proto == (set ? vm->set_proto : vm->map_proto)) shape = set ? SYNTH_SHAPE_SET : SYNTH_SHAPE_MAP;
            else if (proto < 0x3fffff00u && !ln_young(vm, proto)) shape = 0xc0000000u | proto | set;
            break;
        }
        case CELL_REGEXP: if (LF(o + OFF_RE_PROPS) == 0 && LF(o + OFF_RE_PROTO) == vm->regexp_proto && vm->regexp_proto) shape = SYNTH_SHAPE_REGEXP; break;
        case CELL_WEAKMAP: if (LF(o + 16u) == 0 && LF(o + 8u) == vm->weakmap_proto && vm->weakmap_proto) shape = SYNTH_SHAPE_WEAKMAP; break;
        default: break;
        }
    } else if (TAG(o) == STAG_STRING) shape = SYNTH_SHAPE_STRING;
    else if (TAG(o) == STAG_SMI || TAG(o) == STAG_BOXED_DOUBLE) shape = SYNTH_SHAPE_NUMBER;
    return shape != 0 ? (uint64_t)shape << 32 : LN_NO_KEY;
}
/* An own property of a function, in the object that holds those. `base` is its slot. */
#define LN_FUNCTION_PROP 0xffu
/* The shape tells the kind of a receiver, so the name takes the place of the kind. */
LN_IN uint64_t ln_tag(uint64_t key, uint32_t atom) { return (key & ~UINT64_C(0xffff)) | atom; }
LN_IN LProp *ln_prop(uint64_t tag) { return &ln_props[tag * UINT64_C(0x9e3779b97f4a7c15) >> 52]; }
LN_IN LPut *ln_stored(uint64_t tag) { return &ln_puts[tag * UINT64_C(0x9e3779b97f4a7c15) >> 54]; }
LN_IN LRare *ln_rarely(uint64_t tag) { return &ln_rare[tag * UINT64_C(0x9e3779b97f4a7c15) >> 54]; }
/* Is this a value that no minor collection moves? */
LN_IN int ln_settled(const VmState *vm, uint32_t v) { return v != SV_EMPTY && (!((0x2fu >> TAG(v)) & 1u) || !ln_young(vm, v & ~7u)); }
/* A slot behind the inline ones. Free room holds SV_EMPTY, and the cell 0, which stands for no storage, has none. */
LN_IN uint32_t ln_overflow_slot(const uint8_t *cage, uint32_t o, uint32_t off) {
    uint32_t ov = LF(o + OFF_OBJ_OVERFLOW);
    return LIKELY((off - OFF_OBJ_SLOTS) >> 2 < LH(ov) >> 32) ? LF(ov + OFF_SVA_SLOTS + off - OFF_OBJ_SLOTS) : SV_EMPTY;
}
LN_IN uint32_t ln_ov_cell(const uint8_t *cage, const uint8_t *cell, uint32_t off) {
    uint32_t ov = LN_AT(cell, OFF_OBJ_OVERFLOW), d = off - (LN_FAR + OFF_OBJ_SLOTS);
    return LIKELY((d >> 2) < LH(ov) >> 32) ? LF(ov + OFF_SVA_SLOTS + d) : SV_EMPTY;
}
/* The getter and the setter behind an entry for `o`, which `base` holds unless it is 0. */
LN_IN uint32_t ln_pair(const uint8_t *cage, uint32_t o, const LRare *p, uint32_t part) {
    uint32_t at = p->base != 0 ? p->base : o, room = ((uint32_t)LH(at) >> 16) * 4u, pair = p->off - OFF_OBJ_SLOTS < room ? LF(at + p->off) : ln_overflow_slot(cage, at, p->off - room);
    return TAG(pair) == STAG_CELL ? LF((pair & ~7u) + part) : SV_EMPTY;
}
/* The compiled function behind `cv` when it takes its arguments in registers alone. */
LN_IN LFn ln_quickly(const VmState *vm, uint32_t cv) {
    const uint8_t *cage = LN_CAGE;
    if (UNLIKELY(TAG(cv) != 0)) return NULL;
    uint64_t h = LH(cv);
    return LIKELY((uint8_t)h == CELL_CLOSURE) && LIKELY(LF(cv + OFF_CL_MOD_ID) == vm->cur_module_id) ? ln_quick[h >> 32] : NULL;
}
LN_IN void ln_rare_is(const VmState *vm, uint64_t tag, uint32_t off, uint32_t base, uint32_t kind) {
    LRare *r = ln_rarely(tag);
    *r = (LRare){ tag, off, base, kind, 0, NULL };
    uint32_t get = kind == PIC_PROTO_GETTER ? ln_pair(LN_CAGE, 0, r, 16u) : SV_EMPTY;
    if (TAG(get) == 0 && !ln_young(vm, get)) { r->get = get; r->fn = ln_quickly(vm, get); }
    ln_note(LN_PROPS + LN_PUTS + (size_t)(r - ln_rare));
}
LN_NI void ln_share(uint32_t atom, uint64_t key, const Pic4 *pic) {
    LN_VM;
    const PicEntry *e = key == LN_NO_KEY ? NULL : ln_entry(pic, (uint32_t)(key >> 32));
    uint64_t tag = ln_tag(key, atom);
    PicEntry far;
    if (e == NULL && key >> 62 == 1u && (e = ln_entry(pic, (uint32_t)(key >> 32) & 0x1fffffffu)) != NULL) {
        uint32_t kind = e->kind_epoch & 0xffu;
        if ((kind == PIC_OWN_INLINE || kind == PIC_OWN_OVERFLOW) && !ibex_aot_ambiguous_shape(vm, e->shape_id)) ln_rare_is(vm, tag, 0, e->slot + (kind == PIC_OWN_OVERFLOW ? e->aux_u32 : 0), LN_FUNCTION_PROP);
        return;
    }
    if (e == NULL) {
        /* A site with many shapes keeps them in the shared table of the interpreter. */
        uint32_t shape = (uint32_t)(key >> 32), name = (vm->cur_module_id << 16) | atom;
        const MegaGetEntry *m = &vm->mega_get[((shape * 2654435761u) ^ (name * 40503u)) & 4094u];
        if (m->shape_id != shape || m->mod_key != name) m++;
        if (key == LN_NO_KEY || m->shape_id != shape || m->mod_key != name) return;
        far = (PicEntry){ .shape_id = shape, .slot = m->slot, .aux_u32 = m->aux_u32, .kind_epoch = m->kind_epoch };
        e = &far;
    }
    uint32_t kind = e->kind_epoch & 0xffu, slot = e->slot, base = e->aux_u32, cap = (uint32_t)key >> 16, v = SV_EMPTY;
    if (e == &far && kind != PIC_OWN_INLINE && kind != PIC_OWN_OVERFLOW && ln_young(vm, base)) return;
    if (kind == PIC_OWN_INLINE) { if (slot >= cap) return; }
    else if (kind == PIC_OWN_OVERFLOW) { slot += base; if (slot < cap) return; slot -= cap; }
    else if (kind == PIC_OWN_GETTER) base = 0;
    else if (kind == PIC_REGEXP_LAST_INDEX) slot = 0;
    else if (kind > PIC_ARRAY_LEN_PUT || !((1u << PIC_PROTO_INLINE | 1u << PIC_PROTO_OVERFLOW | 1u << PIC_PROTO_GETTER | 1u << PIC_ABSENT | 1u << PIC_COLL_SIZE | 1u << PIC_DATAVIEW_BYTE_LEN
        | 1u << PIC_TA_BYTE_LEN | 1u << PIC_TA_BYTE_OFFSET | 1u << PIC_TA_BUFFER | 1u << PIC_AB_BYTE_LEN) >> kind & 1u) || (e->kind_epoch >> 8) != (vm->proto_epoch & 0xffffffu)) return;
    /* Each site pays for its own walk of a long chain, so its result must stay in the cache of that site. */
    else if (UNLIKELY(vm->lean_deep_chain)) return;
    if ((uint8_t)key == CELL_OBJECT && ibex_aot_ambiguous_shape(vm, (uint32_t)(key >> 32))) return;
    uint32_t off = OFF_OBJ_SLOTS + slot * 4u;
    if (kind == PIC_ABSENT) v = SV_UNDEFINED;
    else if (kind == PIC_PROTO_INLINE) v = LF(base + off);
    else if (kind == PIC_PROTO_OVERFLOW) v = ln_overflow_slot(cage, base, off);
    LProp *p = ln_prop(tag);
    if (kind == PIC_OWN_INLINE) *p = (LProp){ tag, off, SV_EMPTY };
    else if (kind == PIC_OWN_OVERFLOW) *p = (LProp){ tag, LN_FAR | off, SV_EMPTY };
    else if (ln_settled(vm, v)) { *p = (LProp){ tag, 0, v }; ln_note((size_t)(p - ln_props)); }
    else ln_rare_is(vm, tag, off, base, kind);
}
/* `n` bytes at `i` of a DataView over a live buffer of a fixed length, else NULL. A detached one has no length. */
LN_IN uint8_t *ln_range(const VmState *vm, uint32_t o, uint32_t i, uint32_t n, int write) {
    const uint8_t *cage = LN_CAGE;
    uint64_t h = LH(o);
    if (UNLIKELY((h & (0xffu | FLAG_DATAVIEW)) != (CELL_OBJECT | FLAG_DATAVIEW)) || UNLIKELY(h >> 32 != vm->dataview_shape_id) || UNLIKELY((uint32_t)h >> 16 < 3u)) return NULL;
    uint32_t buffer = LF(o + 16u), off = LF(o + 20u), len = LF(o + 24u);
    if (UNLIKELY(buffer == 0) || UNLIKELY(TAG(buffer) != 0) || UNLIKELY((off & 0x80000007u) != STAG_SMI) || UNLIKELY((len & 0x80000007u) != STAG_SMI)) return NULL;
    uint64_t b = LH(buffer);
    off >>= 3; len >>= 3;
    if (UNLIKELY((b & (0xffu | FLAG_AB_SHARED | FLAG_AB_RESIZABLE)) != CELL_ARRAY_BUFFER) || UNLIKELY(b >> 32 == 0) || UNLIKELY(off + len > b >> 32) || UNLIKELY(i + n > len)) return NULL;
    uint32_t handle = LF(buffer + OFF_AB_EPT);
    if (UNLIKELY(handle - 1u >= EPT_ARENA_BIT - 1u)) return NULL;
    const EptEntry *e = &vm->ept_entries[handle & EPT_INDEX_MASK];
    if (UNLIKELY((uint8_t)e->tag_flags != EPT_KIND_BUFFER && (write || (uint8_t)e->tag_flags != EPT_KIND_BUFFER_RO))) return NULL;
    return (uint8_t *)e->ptr + off + i;
}
/* @ref LLP 0024#242-property-access — skipping a new local entry changes
 * whether this site pays for a later long prototype walk. */
LN_IN int ln_site_seen(const VmState *vm, LSite *c, uint64_t key) {
    uint32_t shape = (uint32_t)(key >> 32);
    if (LIKELY((uint8_t)key != CELL_OBJECT) || LIKELY(c->g.seen == UINT32_MAX) || LIKELY(shape != 0 && c->g.seen == shape)) return 1;
    const Pic4 *ics = vm->funcs[c->fn].ics;
    if (!ics) return 0;
    if (ics[c->ic].entries[3].shape_id) { c->g.seen = UINT32_MAX; return 1; }
    if (shape != 0 && ln_entry(ics + c->ic, shape) != NULL) { c->g.seen = shape; return 1; }
    return 0;
}
LN_IN void ln_site_mark(LSite *c, uint64_t key, const Pic4 *pic) {
    if (pic->entries[3].shape_id) c->g.seen = UINT32_MAX;
    else if ((uint8_t)key == CELL_OBJECT && ln_entry(pic, (uint32_t)(key >> 32)) != NULL) c->g.seen = (uint32_t)(key >> 32);
}
/* The length of a DataView of a live buffer. */
LN_LEAF_STORE uint32_t ln_view_length_far(uint32_t o) {
    LN_VM;
    const uint8_t *data;
    uint32_t len;
    return dataview_bytes(vm, cage, PTAG_OBJECT | (uint64_t)o, &data, &len) && len < (1u << 28) ? SMI(len) : SV_EMPTY;
}
LN_LEAF_STORE uint32_t ln_view_length(uint32_t o) {
    LN_VM;
    uint32_t buffer = LF(o + 16u), off = LF(o + 20u), len = LF(o + 24u);
    uint64_t b = LH(TAG(buffer) == 0 ? buffer : 0);
    return LIKELY((((off ^ STAG_SMI) | (len ^ STAG_SMI)) & 0x80000007u) == 0) && LIKELY((b & (0xffu | FLAG_AB_SHARED | FLAG_AB_RESIZABLE)) == CELL_ARRAY_BUFFER) && LIKELY(b >> 32 != 0)
        && LIKELY((off >> 3) + (len >> 3) <= b >> 32) ? len : ln_view_length_far(o);
}
LN_IN uint32_t ln_count(uint64_t n) { return n < (1u << 28) ? SMI(n) : SV_EMPTY; }
/* Where an object with room for `cap` own properties keeps the one with this number. */
LN_IN uint32_t ln_offset(uint32_t slot, uint32_t cap) { return slot < cap ? OFF_OBJ_SLOTS + slot * 4u : LN_FAR + OFF_SVA_SLOTS + (slot - cap) * 4u; }
/* How often a site has read from a prototype what it could not keep, because a minor collection can still move it. */
static uint32_t ln_unsettled;
/* The value behind an entry. SV_EMPTY is a miss or a getter. */
LN_LEAF_STORE uint32_t ln_read_rare(uint32_t o, const LRare *p) {
    LN_VM;
    switch (p->kind) {
    case LN_FUNCTION_PROP: {
        uint32_t props = LF(o + OFF_NF_PROPS), cap = (uint32_t)LH(props) >> 16;
        return p->base < cap ? LF(props + OFF_OBJ_SLOTS + p->base * 4u) : ln_overflow_slot(cage, props, OFF_OBJ_SLOTS + (p->base - cap) * 4u);
    }
    case PIC_COLL_SIZE: case PIC_AB_BYTE_LEN: return ln_count(LH(o) >> 32);
    case PIC_TA_BYTE_LEN: return ln_count(LF(o + OFF_TA_BYTE_LEN));
    case PIC_TA_BYTE_OFFSET: return ln_count(LF(o + OFF_TA_BYTE_OFFSET));
    case PIC_TA_BUFFER: return LF(o + OFF_TA_BUFFER);
    case PIC_DATAVIEW_BYTE_LEN: return ln_view_length(o);
    case PIC_REGEXP_LAST_INDEX: return LF(o + OFF_RE_LAST_INDEX);
    case PIC_PROTO_INLINE: ln_unsettled++; return LF(p->base + p->off);
    case PIC_PROTO_OVERFLOW: ln_unsettled++; return ln_overflow_slot(cage, p->base, p->off);
    default: return SV_EMPTY;
    }
}
/* Fuel for a builtin as a getter depends on whether its site has seen it, so only `ln_get` calls one. */
LN_IN int ln_calls(const uint8_t *cage, uint32_t get, uint32_t kind) { return get != SV_EMPTY && TAG(get) == 0 && (uint8_t)LH(get) == kind; }
LN_IN uint32_t ln_known(const uint8_t *cage, uint32_t o, const LProp *p) {
    /* Own slots and values take turns here, so choose without a jump. */
    const uint8_t *at = p->off != 0 ? cage + o + p->off : (const uint8_t *)&p->val;
    return UNLIKELY(p->off & LN_FAR) ? ln_overflow_slot(cage, o, p->off - LN_FAR) : ((const LField *)at)->v;
}
/* What the tables tell about a property. SV_EMPTY is a miss or a getter. */
LN_IN uint32_t ln_read(VmState *vm, uint32_t o, uint64_t tag) {
    const LProp *p = ln_prop(tag);
    if (LIKELY(p->tag == tag)) return ln_known(LN_CAGE, o, p);
    const LRare *r = ln_rarely(tag);
    return r->tag == tag ? ln_read_rare(o, r) : SV_EMPTY;
}
/* The getter that they tell. */
LN_IN uint32_t ln_getter(const uint8_t *cage, uint32_t o, uint64_t tag) {
    const LRare *r = ln_rarely(tag);
    return r->tag != tag ? SV_EMPTY : r->get != 0 ? r->get : r->kind == PIC_PROTO_GETTER || r->kind == PIC_OWN_GETTER ? ln_pair(cage, o, r, 16u) : SV_EMPTY;
}
/* A module getter in `ln_aways`, tagged as an immediate above `SV_TRUE`, which no JS value has. */
#define LN_AWAY_BIT (1u << 28)
#define LN_AWAY_METH (1u << 11)
#define LN_AWAY_TAG(idx, meth, atom) (LN_AWAY_BIT | ((uint32_t)(atom) << 12) | ((uint32_t)(meth) << 11) | ((uint32_t)(idx) << 3) | STAG_IMMEDIATE)
LN_IN int ln_special(uint32_t v) { return UNLIKELY(TAG(v) == STAG_IMMEDIATE && (v - 15u) > 24u); }
LN_LEAF_STORE uint32_t ln_resolve(uint32_t o, uint32_t v);
/* Give a site what the table knows about `key`. */
LN_IN void ln_teach(LSite *c, uint64_t key, const LProp *p) {
    c->g.key = key;
    c->off = p->off; c->val = (p->off & LN_FAR) ? SV_EMPTY : p->val;
    if (p->off == 0) ln_hold(&c->g);
}
/* The key of a receiver that is a string, or an array or an object without own surprises, else LN_NO_KEY. */
LN_IN uint64_t ln_plain_key(const VmState *vm, uint32_t o) {
    const uint8_t *cage = LN_CAGE;
    if (TAG(o) == STAG_STRING) return (uint64_t)SYNTH_SHAPE_STRING << 32;
    if (UNLIKELY(TAG(o) != 0)) return LN_NO_KEY;
    uint64_t h = LH(o);
    if (LIKELY((uint8_t)h == CELL_OBJECT)) return h & LMASK;
    return (uint8_t)h == CELL_ARRAY && LF(o + OFF_ARR_PROPS) == 0 && LF(o + OFF_ARR_PROTO) == vm->array_proto ? (uint64_t)SYNTH_SHAPE_ARRAY << 32 : LN_NO_KEY;
}
/* A property of `self` whose getter only reads the slot at `off` of the cell `from`, as those of a module do. `units` is
 * the fuel that a method call pays for it: the runtime runs other getters there without a charge for their start. */
typedef struct { _Alignas(64) LGuard g; uint64_t key; uint32_t self, atom, from, off, units; } LAway;
static LAway ln_aways[256];
#define LN_AWAY(o, atom) (&ln_aways[((o) ^ (atom) << 16) * 0x9e3779b1u >> 24])
LN_IN uint32_t ln_away_at(VmState *vm, uint32_t o, uint32_t atom, int method);
/* The same without calling anything. */
LN_LEAF_STORE uint32_t ln_peek_far(uint32_t o, LSite *c) {
    LN_VM;
    uint64_t key = ln_key(vm, o), tag = ln_tag(key, c->atom);
    if (!ln_site_seen(vm, c, key)) return SV_EMPTY;
    const LProp *p = ln_prop(tag);
    if (UNLIKELY(p->tag != tag)) {
        uint32_t v = ln_read(vm, o, tag);
        if (v != SV_EMPTY) return v;
        v = ln_away_at(vm, o, c->atom, 0);
        if (v != SV_EMPTY && TAG(o) == 0 && (uint8_t)LH(o) == CELL_OBJECT && ln_learns(&c->g, &c->vote, key)) {
            c->g.key = key; c->off = 0; c->val = LN_AWAY_TAG((uint32_t)(LN_AWAY(o, c->atom) - ln_aways), 0u, c->atom); ln_hold(&c->g);
        }
        return v;
    }
    if (ln_learns(&c->g, &c->vote, key)) ln_teach(c, key, p);
    return ln_known(cage, o, p);
}
LN_LEAF_STORE uint32_t ln_peek(uint32_t o, LSite *c) {
    LN_VM;
    uint64_t key = ln_plain_key(vm, o), tag = ln_tag(key, c->atom);
    const LProp *p = ln_prop(tag);
    if (UNLIKELY((uint8_t)key == CELL_OBJECT && c->g.seen != UINT32_MAX && c->g.seen != (uint32_t)(key >> 32)) || UNLIKELY(p->tag != tag) || UNLIKELY(c->g.left == 0)) return ln_peek_far(o, c);
    c->g.left--;
    return ln_known(cage, o, p);
}
LN_LEAF_STORE uint32_t ln_peek_method(uint32_t o, LSite *c) {
    LN_VM;
    uint32_t v = ln_away_at(vm, o, c->atom, 1);
    return LIKELY(v != SV_EMPTY) ? v : ln_peek(o, c);
}
/* The same for the names of what builtin objects keep in a field, such as `size` and `byteLength`. A key with this mark,
 * which no receiver has, is one of views whose length the site asks for. */
#define LN_MEASURED UINT64_C(0x100)
LN_LEAF_STORE uint32_t ln_peek_field(uint32_t o, LSite *c) {
    LN_VM;
    uint64_t key = ln_key(vm, o), tag = ln_tag(key, c->atom);
    if (!ln_site_seen(vm, c, key)) return SV_EMPTY;
    const LRare *r = ln_rarely(tag);
    if (UNLIKELY(r->tag != tag)) return ln_peek(o, c);
    if (r->kind == PIC_DATAVIEW_BYTE_LEN && c->g.key == 0) { c->g.key = key | LN_MEASURED; ln_hold(&c->g); }
    return ln_read_rare(o, r);
}
LN_LEAF_STORE uint32_t ln_peek_rare(uint32_t o, LSite *c) {
    LN_VM;
    return LIKELY(TAG(o) == 0) && LIKELY(((LH(o) & LMASK) | LN_MEASURED) == c->g.key) ? ln_view_length(o) : ln_peek_field(o, c);
}
LN_NI uint32_t ln_calln(LRoot *top, uint32_t cv, uint32_t tv, const uint32_t *args, uint32_t argc);
/* Call an accessor or a method that the runtime has found. */
LN_NI uint32_t ln_call_wide(uint64_t cv, uint64_t tv, const uint64_t *args, uint32_t argc) {
    LN_VM;
    uint64_t ret = ETAG_UNDEFINED;
    CallFrame *fp = vm->fp;
    int32_t st = ibex_aot_compact_call_noleaf(vm, fp, cv, tv, args, (uint64_t)argc << 48, &ret);
    vm->fp = fp; vm->record_box_floor = 0;
    if (UNLIKELY(st != DISPATCH_OK)) { if (vm->status == DISPATCH_OK) vm->status = st; return SV_EMPTY; }
    return ln_pack(vm, ret);
}
extern int32_t ibex_slow_begin_proxy_get(VmState *, uint64_t, uint64_t, int32_t, uint64_t *) IBEX_COLD;
extern uint64_t ibex_slow_finish_proxy_get(VmState *, uint64_t, uint64_t, uint64_t) IBEX_COLD;
#define LN_PROXY(o) (TAG(o) == 0 && (uint8_t)LH(o) == CELL_PROXY)
/* The steps of the interpreter, which calls the trap like any function: the runtime alone would not charge for it.
 * `name` is a string id, or -1 for the key `k`, or -2 for `length`. */
LN_NI uint32_t ln_proxy_get(LRoot *top, uint32_t o, uint32_t k, int32_t name) {
    LN_VM;
    if (LN_STACK_FULL(top)) return ln_overflow(top);
    LRoot *s = top;
    uint64_t call[5];
    s[0].v = s[1].v = s[2].v = 0;
    top += 3;
    ENTER();
    int ready = ibex_slow_begin_proxy_get(vm, UNP(o), UNP(k), name, call);
    if (vm->status != DISPATCH_OK) return SV_EMPTY;
    if (!ready) return ln_pack(vm, call[0]);
    for (uint32_t i = 0; i < 3u; i++) (void)pack_sv_noalloc(call[i + 2u], &s[i].v);
    uint32_t v = ln_calln(top, (uint32_t)call[0], (uint32_t)call[1], &s->v, 3);
    if (v == SV_EMPTY) return v;
    ENTER();
    return ln_ret(vm, ibex_slow_finish_proxy_get(vm, UNP(s[0].v), UNP(s[1].v), UNP(v)));
}
LN_NI uint32_t ln_call(LRoot *top, uint32_t cv, uint32_t tv, uint32_t a0, uint32_t a1, uint32_t a2, uint32_t argc);
/* Call a getter, or a setter with `v`. A function that only reads properties does not check the stack itself. */
LN_NI uint32_t ln_access(LRoot *top, uint32_t f, uint32_t o, uint32_t v, uint32_t argc) {
    LN_VM;
    return LN_STACK_FULL(top) ? ln_overflow(top) : ln_call(top, f, o, v, SV_UNDEFINED, SV_UNDEFINED, argc);
}
/* The compiled getter that the prototype of a plain object has, else NULL. `get` is its closure. */
LN_IN LFn ln_quick_getter(const VmState *vm, const LRoot *top, uint32_t o, uint32_t atom, uint32_t *get) {
    const uint8_t *cage = LN_CAGE;
    if (UNLIKELY(TAG(o) != 0) || UNLIKELY((uint8_t)LH(o) != CELL_OBJECT)) return NULL;
    uint64_t tag = ln_tag(LH(o), atom);
    const LRare *r = ln_rarely(tag);
    *get = r->get;
    return UNLIKELY(r->tag != tag) || LN_STACK_FULL(top) ? NULL : r->fn;
}
/* What such a getter gives the site, or SV_EMPTY. */
LN_IN uint32_t ln_away_at(VmState *vm, uint32_t o, uint32_t atom, int method) {
    const uint8_t *cage = LN_CAGE;
    const LAway *w = LN_AWAY(o, atom);
    if (UNLIKELY(w->self != o) || UNLIKELY(w->atom != atom) || UNLIKELY((LH(o) & LMASK) != w->g.key) || UNLIKELY(w->key != 0 && (LH(w->from) & LMASK) != w->key) || UNLIKELY(vm->fuel_budget_left <= 1u)) return SV_EMPTY;
    uint32_t v = UNLIKELY(w->off & LN_FAR) ? ln_overflow_slot(cage, w->from, w->off - LN_FAR) : LF(w->from + w->off);
    if (UNLIKELY(v == SV_EMPTY)) return v;
    vm->fuel_budget_left -= method ? w->units : 1u;
    return v;
}
LN_IN uint32_t ln_away(VmState *vm, uint32_t o, LSite *c, int method) { return ln_away_at(vm, o, c->atom, method); }
LN_IN uint32_t ln_resolve_in(VmState *vm, const uint8_t *cage, uint32_t o, uint64_t okey, uint32_t v) {
    if (UNLIKELY((v & LN_AWAY_BIT) == 0)) return SV_EMPTY;
    const LAway *w = &ln_aways[(v >> 3) & 255u];
    uint32_t from = w->from;
    if (UNLIKELY(((w->self ^ o) | (w->atom ^ ((v >> 12) & 0xffffu))) != 0)
        || UNLIKELY(okey != w->g.key) || UNLIKELY(w->key != 0 && (LH(from) & LMASK) != w->key)
        || UNLIKELY(vm->fuel_budget_left <= 1u)) return SV_EMPTY;
    int32_t off = (int32_t)w->off;
    uint32_t r = LIKELY(off < 0) ? ln_overflow_slot(cage, from, (uint32_t)off - LN_FAR) : LF(from + (uint32_t)off);
    if (UNLIKELY(r == SV_EMPTY)) return r;
    vm->fuel_budget_left -= (v & LN_AWAY_METH) ? w->units : 1u;
    return r;
}
LN_LEAF_STORE uint32_t ln_resolve(uint32_t o, uint32_t v) { LN_VM; return ln_resolve_in(vm, cage, o, LH(o) & LMASK, v); }
LN_NI void ln_away_learn(uint32_t o, uint32_t atom, uint32_t get);
LN_COLD_NI uint32_t ln_get_slow(LRoot *top, uint32_t o, LSite *c) {
    LN_VM;
    uint64_t key = ln_key(vm, o), tag = ln_tag(key, c->atom), ov, r = ETAG_UNDEFINED, getter = 0;
    if (ln_site_seen(vm, c, key)) {
        uint32_t get = ln_getter(cage, o, tag), v = ln_read(vm, o, tag);
        if (v != SV_EMPTY) return v;
        if (get == SV_UNDEFINED) return get;
        if (ln_calls(cage, get, CELL_CLOSURE) || (c->native == key >> 32 && ln_calls(cage, get, CELL_NATIVE_FN))) return ln_access(top, get, o, SV_UNDEFINED, 0);
    }
    if (LN_PROXY(o)) return ln_proxy_get(top, o, SV_UNDEFINED, (int32_t)c->atom);
    ENTER();
    Pic4 *pic = ln_pic(vm, c);
    ov = UNP(o);
    int found = ibex_aot_compact_get_by_id(vm, cage, ov, (uint16_t)c->atom, pic, &r);
    if (found != 1 && found != 2) {
        r = ibex_slow_get_by_id_dispatch(vm, ov, c->atom, pic, &getter);
        if (vm->status != DISPATCH_OK) return SV_EMPTY;
    }
    ln_share(c->atom, key, pic);
    ln_site_mark(c, key, pic);
    if (found == 2) {
        if (ln_calls(cage, (uint32_t)r, CELL_NATIVE_FN)) c->native = (uint32_t)(key >> 32);
        return ln_access(top, (uint32_t)r, o, SV_UNDEFINED, 0);
    }
    return getter != 0 ? ln_call_wide(getter, ov, NULL, 0) : ln_pack(vm, r);
}
LN_NI uint32_t ln_bound(LRoot *top, uint32_t cv, uint32_t tv, uint32_t a0, uint32_t a1, uint32_t a2, uint32_t argc);
/* The getter that a plain object has itself. The exports of a module are often such ones, bound to a name. */
LN_COLD_NI uint32_t ln_get_own(LRoot *top, uint32_t o, LSite *c, const LRare *r) {
    LN_VM;
    uint32_t get = ln_pair(cage, o, r, 16u);
    LFn f = ln_quickly(vm, get);
    ln_away_learn(o, c->atom, get);
    if (f != NULL) return f(top, get, o, SV_UNDEFINED, SV_UNDEFINED, SV_UNDEFINED, SV_UNDEFINED);
    if (LIKELY(c->native == LH(o) >> 32) && LIKELY(TAG(get) == 0) && LIKELY((LH(get) & UINT64_C(0xffffffff000000ff)) == ((uint64_t)BID_BOUND_CALLBACK << 32 | CELL_NATIVE_FN))) return ln_bound(top, get, o, SV_UNDEFINED, SV_UNDEFINED, SV_UNDEFINED, 0);
    return ln_get_slow(top, o, c);
}
/* The property after `ln_peek` has missed. */
LN_COLD uint32_t ln_get(LRoot *top, uint32_t o, LSite *c) {
    LN_VM;
    uint32_t v = ln_away(vm, o, c, 0);
    if (LIKELY(v != SV_EMPTY)) return v;
    if (LIKELY(TAG(o) == 0) && LIKELY((uint8_t)LH(o) == CELL_OBJECT) && !LN_STACK_FULL(top)) {
        uint64_t tag = ln_tag(LH(o), c->atom);
        const LRare *r = ln_rarely(tag);
        if (LIKELY(r->tag == tag)) {
            if (LIKELY(r->fn != NULL)) return r->fn(top, r->get, o, SV_UNDEFINED, SV_UNDEFINED, SV_UNDEFINED, SV_UNDEFINED);
            if (r->kind == PIC_OWN_GETTER) return ln_get_own(top, o, c, r);
        }
    }
    return ln_get_slow(top, o, c);
}
/* The same for the callee of a method call. */
LN_COLD uint32_t ln_get_method(LRoot *top, uint32_t o, LSite *c) {
    LN_VM;
    uint32_t v = ln_away(vm, o, c, 1);
    if (LIKELY(v != SV_EMPTY)) return v;
    uint64_t key = ln_key(vm, o), tag = ln_tag(key, c->atom), ov = UNP(o), cv;
    const LRare *r = ln_rarely(tag);
    if (r->tag == tag && r->kind == PIC_OWN_GETTER) ln_away_learn(o, c->atom, ln_pair(cage, o, r, 16u));
    ENTER();
    Pic4 *pic = ln_pic(vm, c);
    if (!ibex_aot_get_callee(vm, cage, ov, (uint16_t)c->atom, pic, &cv)) {
        cv = ibex_slow_get_prop_for_call(vm, &ov, c->atom, pic);
        if (UNLIKELY(vm->status != DISPATCH_OK)) return SV_EMPTY;
    }
    ln_share(c->atom, key, pic);
    return pack_sv_noalloc(cv, &v) ? v : SV_UNDEFINED;
}
/* An own slot. It holds a value in every object of a shape with its property, so SV_EMPTY needs no test. */
LN_IN uint32_t ln_slot(const uint8_t *cell, uint32_t off) {
    uint32_t v = LN_AT(cell, off);
    if (LN_STRESS && v == SV_EMPTY) __builtin_trap();
    return v;
}
/* Whether the site knows the receiver, and then the property. */
LN_IN int ln_knows(const uint8_t *cage, uint32_t o, const LSite *c) { return LIKELY(TAG(o) == 0) && LIKELY((LH(o) & LMASK) == c->g.key); }
LN_LEAF_STORE uint32_t ln_known_val(uint32_t o, const LSite *c) {
    uint32_t v = c->val;
    return UNLIKELY(ln_special(v)) ? ln_resolve(o, v) : v;
}
LN_IN uint32_t ln_known_field(const uint8_t *cage, uint32_t o, const LSite *c) {
    int32_t f = (int32_t)c->off;
    uint32_t v = LIKELY(f > 0) ? ln_slot(LN_CELL(o), (uint32_t)f) : f < 0 ? ln_ov_cell(cage, LN_CELL(o), (uint32_t)f) : c->val;
    return UNLIKELY(ln_special(v)) ? ln_resolve(o, v) : v;
}
/* The slot at `off`, or `val` when that is 0. For methods, which prototypes have as often: the choice takes no jump. */
LN_IN uint32_t ln_either(const uint8_t *cage, const uint8_t *cell, uint32_t off, const uint32_t *val) {
    if (UNLIKELY((int32_t)off < 0)) return ln_ov_cell(cage, cell, off);
    const uint8_t *at = cell + off;
    return ((const LField *)(__builtin_unpredictable(off != 0) ? at : (const uint8_t *)val))->v;
}

LN_COLD void ln_barrier(uint32_t o) { LN_VM; ibex_slow_write_barrier(vm, o); }
LN_IN void ln_wb(VmState *vm, uint32_t o, uint64_t h, uint32_t v) {
    if (UNLIKELY(((uint32_t)h & FLAG_REMEMBERED) == 0) && UNLIKELY(!ln_young(vm, o))) {
        if (((0x2fu >> TAG(v)) & 1u) && ln_young(vm, v & ~7u)) ln_barrier(o);
    }
}
/* Put an old object on the list of the collector before several stores. */
LN_IN void ln_remember(VmState *vm, uint32_t o) {
    const uint8_t *cage = LN_CAGE;
    if (UNLIKELY(TAG(o) == 0) && UNLIKELY(!ln_young(vm, o)) && UNLIKELY(((uint32_t)LH(o) & FLAG_REMEMBERED) == 0)) ln_barrier(o);
}
LN_IN void ln_remember_obj(VmState *vm, uint32_t o, const uint8_t *b) {
    if (UNLIKELY(!ln_young(vm, o)) && UNLIKELY((((const LHead *)b)->v & FLAG_REMEMBERED) == 0)) ln_barrier(o);
}
/* Stores tell what they did: 0 is nothing, and 2 that they changed the shape. This one takes a cached own slot, or
 * adds the cached property. */
LN_IN int ln_put_hit(VmState *vm, uint8_t *cage, uint32_t o, uint32_t v, const LSite *c) {
    if (UNLIKELY(TAG(o) != 0)) return 0;
    uint64_t h = LH(o);
    if (UNLIKELY((h & LMASK) != c->g.key)) return 0;
    LH(o) = c->next != 0 ? (uint32_t)h | (uint64_t)c->next << 32 : h;
    LF(o + c->off) = v;
    ln_wb(vm, o, h, v);
    return c->next != 0 ? 2 : 1;
}
LN_IN uint32_t ln_bump(VmState *vm, uint32_t size);
/* More overflow storage for `o`, whose next property has the slot `i` there, or 0. */
LN_LEAF_STORE uint32_t ln_more_room(uint32_t o, uint32_t i) {
    LN_VM;
    uint32_t from = LF(o + OFF_OBJ_OVERFLOW), cap = from == 0 ? 4u : (uint32_t)(LH(from) >> 32) * 2u, p;
    if (i != (from == 0 ? 0 : LF(from + OFF_SVA_LEN)) || cap - 1u >= 128u || (!ln_young(vm, o) && !(LH(o) & FLAG_REMEMBERED)) || (p = ln_bump(vm, (16u + cap * 4u + 7u) & ~7u)) == 0) return 0;
    LH(p) = CELL_SV_ARRAY | ((uint64_t)cap << 32); LW(p + OFF_SVA_LEN) = i;
    for (uint32_t k = 0; k < cap; k++) LF(p + OFF_SVA_SLOTS + k * 4u) = k < i ? LF(from + OFF_SVA_SLOTS + k * 4u) : SV_EMPTY;
    return LF(o + OFF_OBJ_OVERFLOW) = p;
}
/* A store that calls nothing. It leaves an old object alone that the collector must first hear of. */
LN_IN int ln_poke_at(VmState *vm, uint32_t o, uint32_t v, const LPut *p) {
    uint8_t *cage = LN_CAGE;
    uint32_t to = o, off = p->off & ~LN_FAR, len = 0, i = (off - OFF_SVA_SLOTS) >> 2;
    if (UNLIKELY(p->off & LN_FAR)) {
        to = LF(o + OFF_OBJ_OVERFLOW);
        if (p->next != 0 && UNLIKELY(to == 0 || i >= LH(to) >> 32)) to = ln_more_room(o, i);
        if (to == 0 || i > (len = LF(to + OFF_SVA_LEN)) || (p->next == 0 && i == len)) return 0;
    }
    if (UNLIKELY(!ln_young(vm, to)) && !(LH(to) & FLAG_REMEMBERED) && !ln_settled(vm, v)) return 0;
    if (UNLIKELY(p->off & LN_FAR) && i == len) LF(to + OFF_SVA_LEN) = i + 1u;
    if (p->next != 0) LH(o) = (uint32_t)LH(o) | ((uint64_t)p->next << 32);
    LF(to + off) = v;
    return p->next != 0 ? 2 : 1;
}
/* What the table knows about a store to `o`, else NULL. */
LN_IN const LPut *ln_known_store(const VmState *vm, uint32_t o, uint32_t atom) {
    const uint8_t *cage = LN_CAGE;
    if (UNLIKELY(TAG(o) != 0) || UNLIKELY((uint8_t)LH(o) != CELL_OBJECT)) return NULL;
    uint64_t tag = ln_tag(LH(o), atom);
    const LPut *p = ln_stored(tag);
    return LIKELY(p->tag == tag) ? p : NULL;
}
LN_LEAF_STORE int ln_poke(uint32_t o, uint32_t v, LSite *c) {
    LN_VM;
    const LPut *p = ln_known_store(vm, o, c->atom);
    if (p == NULL) return 0;
    if (ln_learns(&c->g, &c->vote, LH(o) & LMASK) && !(p->off & LN_FAR)) {
        c->g.key = LH(o) & LMASK; c->off = p->off; c->next = p->next;
        if (p->next != 0) ln_hold(&c->g);
    }
    return ln_poke_at(vm, o, v, p);
}
/* Marks the entries of setters among those of getters. No shape of an object has this bit. */
#define LN_SETS (UINT64_C(1) << 63)
LN_NI void ln_share_put(uint32_t atom, uint64_t h, const Pic4 *pic) {
    LN_VM;
    uint32_t shape = (uint32_t)(h >> 32), cap = (uint32_t)h >> 16, name = (vm->cur_module_id << 16) | atom;
    const PicEntry *e = ln_entry(pic, shape);
    PicEntry more;
    if ((uint8_t)h != CELL_OBJECT || vm->lean_deep_chain || ibex_aot_ambiguous_shape(vm, shape)) return;
    if (e == NULL) {
        const MegaGetEntry *m = &vm->mega_put[((shape * 2654435761u) ^ (name * 40503u)) & 1023u];
        if (m->shape_id != shape || m->mod_key != name) return;
        more = (PicEntry){ .shape_id = shape, .slot = m->slot, .aux_u32 = m->aux_u32, .kind_epoch = m->kind_epoch };
        e = &more;
    }
    uint32_t kind = e->kind_epoch & 0xffu, slot = e->slot, add = kind == PIC_ADD_INLINE || kind == PIC_ADD_OVERFLOW;
    if (kind == PIC_OWN_SETTER || (kind == PIC_PROTO_SETTER && (e->kind_epoch >> 8) == (vm->proto_epoch & 0xffffffu) && !ln_young(vm, e->aux_u32))) {
        ln_rare_is(vm, ln_tag(h, atom) | LN_SETS, OFF_OBJ_SLOTS + slot * 4u, kind == PIC_PROTO_SETTER ? e->aux_u32 : 0, kind);
        return;
    }
    if (kind == PIC_OWN_OVERFLOW) slot += e->aux_u32;
    else if (kind != PIC_OWN_INLINE && (!add || (e->kind_epoch >> 8) != (vm->proto_epoch & 0xffffffu))) return;
    uint64_t tag = ln_tag(h, atom);
    LPut *p = ln_stored(tag);
    *p = (LPut){ tag, ln_offset(slot, cap), add ? e->aux_u32 : 0 };
    if (add) ln_note(LN_PROPS + (size_t)(p - ln_puts));
}
/* The store after `ln_poke` has done nothing. */
LN_COLD uint32_t ln_put(LRoot *top, uint32_t o, uint32_t v, LSite *c) {
    LN_VM;
    uint64_t h = TAG(o) == 0 ? LH(o) : 0, ov, vv, setter = 0;
    const LPut *p = ln_known_store(vm, o, c->atom);
    if (p != NULL) {
        uint32_t to = p->off & LN_FAR ? LF(o + OFF_OBJ_OVERFLOW) : o;
        ln_remember(vm, o);
        if (to != 0) ln_remember(vm, to);
        if (ln_poke_at(vm, o, v, p)) return SV_UNDEFINED;
    } else if ((uint8_t)h == CELL_OBJECT) {
        const LRare *r = ln_rarely(ln_tag(h, c->atom) | LN_SETS);
        uint32_t set = r->tag == (ln_tag(h, c->atom) | LN_SETS) ? ln_pair(cage, o, r, 20u) : SV_EMPTY;
        if (ln_calls(cage, set, CELL_CLOSURE)) return ln_access(top, set, o, v, 1);
    }
    ENTER();
    Pic4 *pic = ln_pic(vm, c);
    ov = UNP(o); vv = UNP(v);
    if (!ibex_aot_compact_put_by_id(vm, cage, ov, vv, c->atom, pic)) {
        if ((uint8_t)h == CELL_REGEXP && !(h & FLAG_FROZEN) && LF(o + OFF_RE_PROPS) == 0) {
            const PicEntry *e = ln_entry(pic, SYNTH_SHAPE_REGEXP);
            if (e != NULL && (e->kind_epoch & 0xffu) == PIC_REGEXP_LAST_INDEX) { LF(o + OFF_RE_LAST_INDEX) = v; ln_wb(vm, o, h, v); return SV_UNDEFINED; }
        }
        (void)ibex_slow_put_by_id_dispatch(vm, ov, vv, c->atom, pic, &setter);
        if (vm->status != DISPATCH_OK) return SV_EMPTY;
        if (setter != 0) { ln_share_put(c->atom, h, pic); return ln_call_wide(setter, ov, &vv, 1); }
    }
    ln_share_put(c->atom, h, pic);
    return SV_UNDEFINED;
}
/* The runtime runs a setter behind a global name itself, which is one tick less. */
LN_NI uint32_t ln_put_global(LRoot *top, uint32_t v, LSite *c) {
    LN_VM;
    ENTER();
    Pic4 *pic = ln_pic(vm, c);
    uint64_t ov = UNP(vm->global_obj), vv = UNP(v);
    if (!ibex_aot_compact_put_by_id(vm, cage, ov, vv, c->atom, pic)) (void)ibex_slow_put_by_id_dispatch(vm, ov, vv, c->atom, pic, NULL);
    return ln_ret(vm, ETAG_UNDEFINED);
}
/* @ref LLP 0024#242-property-access — several fields of one object share the check of its shape.
 * What is known about them for receivers of the shape `of`. `g.key` is 0 when that must be looked up again. A field
 * that is not known reads as SV_EMPTY, and one that takes no store has no offset. `val` is the shape after an
 * adding store. */
typedef struct { uint32_t off, val; } LPart;
/* A view stays that of its shape. `exact` is that key when the shape has all planned fields where the module guessed,
 * which nothing can change, and else 0. */
typedef struct LView { LGuard g; struct LView *marked; uint64_t of, exact; const struct LGroup *in; struct LView *next; } LView;
/* @ref LLP 0024#2414-planned-offsets — the names that a guess is about, and the slot of each. */
typedef struct { const uint16_t *name; const uint8_t *slot; uint32_t count; } LPlaces;
/* The names of the fields, with a mark for a store. The parts of a view follow it. For a method or, with `LN_GETTER`,
 * an accessor the high half of the name asks for one function. Its `val` is that closure when a prototype has it, and
 * SV_NULL when a prototype has another one. All views are in `ln_arena`. A look tries the one in `head`, and `way` holds
 * the place of the last one for some bits of the key. */
typedef struct { uint64_t exact; LView *first; } LFront;
typedef struct LGroup { LFront *head; LView *first; const uint64_t *atom; LPlaces plan; uint32_t fields; uint16_t way[16]; LVote vote; LGuard turn; } LGroup;
#define LN_STORE UINT64_C(0x80000000)
#define LN_GETTER (UINT64_C(1) << 63)
#define LN_PART(w, k) (((LPart *)((w) + 1))[k])
static struct { LView v; LPart part[LN_FIELDS]; } ln_nothing = { { .g = { .key = LN_NO_KEY }, .marked = (LView *)((char *)&ln_nothing.v + 1), .of = LN_NO_KEY }, { [0 ... LN_FIELDS - 1] = { 0, SV_EMPTY } } };
/* What code with planned fields holds: an odd address for a view that is not exact. */
#define LN_EXACT(g) (((uintptr_t)(g) & 1u) == 0)
#define LN_VIEW(g) ((LView *)((uintptr_t)(g) & ~(uintptr_t)1))
LN_IN LView *ln_marked(LView *w) { return w->marked; }
enum { LN_VIEWS = 4096, LN_ARENA = 1 << 16 };
static LView *ln_views[LN_VIEWS];
/* shortcut: with the arena full, other shapes use the shared tables. Let it grow when a program has that many. */
typedef struct { _Alignas(16) uint64_t word[2]; } LPlace;
static LPlace ln_arena[LN_ARENA];
/* The first view stays empty. */
static uint32_t ln_used = (sizeof(LView) + 15u) / 16u;
#define LN_WAY(in, key) ((in)->way[(key) >> 32 & 15u])
LN_IN void ln_part_is(LView *w, uint32_t k, const LProp *p) {
    LN_PART(w, k) = (LPart){ p->off, (p->off & LN_FAR) ? SV_EMPTY : p->val };
    if (p->off == 0) ln_hold(&w->g);
}
LN_IN void ln_part_takes(LView *w, uint32_t k, const LPut *p) {
    if (p->off & LN_FAR) return;
    LN_PART(w, k) = (LPart){ p->off, p->next };
    if (p->next != 0) ln_hold(&w->g);
}
LN_IN int ln_is(const VmState *vm, const uint8_t *cage, uint32_t cv, uint32_t fn) {
    return LIKELY(TAG(cv) == 0) && LIKELY((LH(cv) & UINT64_C(0xffffffff000000ff)) == (((uint64_t)fn << 32) | CELL_CLOSURE))
        && LIKELY(LF(cv + OFF_CL_MOD_ID) == vm->cur_module_id);
}
#define LN_WANT(want) ((uint32_t)((want) >> 32 & 0x7fffffffu) - 1u)
/* Where receivers with `key` have the function that `want` asks for, as far as the tables tell. */
LN_IN void ln_ask(VmState *vm, LView *w, LPart *part, uint64_t key, uint64_t want) {
    uint64_t tag = ln_tag(key, (uint16_t)want);
    const LProp *p = ln_prop(tag);
    const LRare *r = ln_rarely(tag);
    uint32_t cv = SV_EMPTY;
    *part = (LPart){ 0, SV_EMPTY };
    if (want & LN_GETTER) { if (r->tag == tag && r->kind == PIC_PROTO_GETTER) cv = ln_pair(LN_CAGE, 0, r, 16u); else if (p->tag == tag) cv = SV_NULL; }
    else if (p->tag == tag && !(p->off & LN_FAR)) { part->off = p->off; cv = p->val; }
    if (part->off == 0 && cv != SV_EMPTY && ln_settled(vm, cv)) { part->val = ln_is(vm, LN_CAGE, cv, LN_WANT(want)) ? cv : SV_NULL; ln_hold(&w->g); }
}
/* That function when `o` has it, SV_NULL when it has another one, and SV_EMPTY when that is not known. */
LN_IN uint32_t ln_member(const VmState *vm, const uint8_t *cage, uint32_t o, const LPart *part, uint32_t fn) {
    if (LIKELY(part->off == 0)) return part->val;
    uint32_t cv = LF(o + part->off);
    return ln_is(vm, cage, cv, fn) ? cv : SV_NULL;
}
static uint64_t ln_exactly(VmState *vm, const LPlaces *plan, uint64_t key) {
    uint8_t slot[LN_FIELDS];
    if (plan->count == 0 || (uint8_t)key != CELL_OBJECT || ibex_aot_ty_layout(vm, (uint32_t)(key >> 32), plan->name, plan->count, slot) == UINT32_MAX) return 0;
    for (uint32_t k = 0; k < plan->count; k++) if (slot[k] != plan->slot[k] || slot[k] >= (uint16_t)(key >> 16)) return 0;
    return key;
}
LN_NI void ln_learn(LView *w) {
    LN_VM;
    const uint64_t *atom = w->in->atom;
    if (w->exact == 0) w->exact = ln_exactly(vm, &w->in->plan, w->of);
    w->marked = w->exact != 0 ? w : (LView *)((uintptr_t)w | 1u);
    for (uint32_t k = 0; k < w->in->fields; k++) {
        uint64_t tag = ln_tag(w->of, (uint16_t)atom[k]);
        const LProp *p = ln_prop(tag);
        const LPut *s = ln_stored(tag);
        LN_PART(w, k) = (LPart){ 0, SV_EMPTY };
        if (atom[k] >> 32 != 0) ln_ask(vm, w, &LN_PART(w, k), w->of, atom[k]);
        else if (!(atom[k] & LN_STORE)) { if (p->tag == tag) ln_part_is(w, k, p); }
        else if (s->tag == tag) ln_part_takes(w, k, s);
    }
    w->g.key = w->of;
}
/* The view for receivers with `key`. */
#define LN_VIEWED(in, key) ln_views[((key) ^ (uintptr_t)(in)) * UINT64_C(0x9e3779b97f4a7c15) >> 52]
LN_LEAF_STORE LView *ln_seek_new(uint32_t o, LGroup *in, uint64_t key) {
    LN_VM;
    LView **at = &LN_VIEWED(in, key), *w = *at;
    if (UNLIKELY(key == LN_NO_KEY)) return &ln_nothing.v;
    if (in->head->first->g.key == 0) in->turn.key = 0;
    int first = ln_learns(&in->turn, &in->vote, key);
    if (in->turn.key == LN_NO_KEY && in->head->exact == 0) { *in->head = (LFront){ 0, &ln_nothing.v }; in->first = &ln_nothing.v; }
    while (w != NULL && (w->of != key || w->in != in)) w = w->next;
    if (UNLIKELY(w == NULL)) {
        uint32_t size = (uint32_t)(sizeof *w + in->fields * sizeof(LPart) + 15u) / 16u;
        if (ln_used + size > LN_ARENA) return &ln_nothing.v;
        w = (LView *)&ln_arena[ln_used]; ln_used += size;
        w->of = key; w->in = in; w->next = *at; *at = w;
    }
    LN_WAY(in, key) = (uint16_t)((LPlace *)w - ln_arena);
    if (UNLIKELY(w->g.key == 0)) ln_learn(w);
    if (first) in->turn.key = key;
    if (w->exact != 0 && (first || in->head->exact == 0)) { *in->head = (LFront){ w->exact, w }; if (in->first == &ln_nothing.v) in->first = w; }
    else if (in->head->exact == 0 && (first || in->head->first == w)) { *in->head = (LFront){ 0, w }; in->first = w; }
    else if (in->head->exact != 0 && w != in->head->first) in->first = w;
    return w;
}
LN_LEAF_STORE LView *ln_seek_far(uint32_t o, LGroup *in, uint64_t key) {
    LN_VM;
    LView *w = LN_VIEWED(in, key);
    while (w != NULL && (w->of != key || w->in != in)) w = w->next;
    if (UNLIKELY(w == NULL) || UNLIKELY(w->g.key == 0) || UNLIKELY(in->turn.left == 0)) return ln_seek_new(o, in, key);
    in->turn.left--;
    LN_WAY(in, key) = (uint16_t)((LPlace *)w - ln_arena);
    if (in->head->exact != 0 && w != in->head->first) in->first = w;
    return w;
}
LN_IN LView *ln_seek_near(VmState *vm, uint32_t o, LGroup *in, uint64_t key) {
    LView *w = (LView *)&ln_arena[LN_WAY(in, key)];
    if (LIKELY(w->g.key == key) && LIKELY(in->turn.left != 0)) { in->turn.left--; return w; }
    return ln_seek_far(o, in, key);
}
/* The same when the header of `o` does not tell its key. */
LN_LEAF_STORE LView *ln_seek_kind(uint32_t o, LGroup *in) {
    LN_VM;
    uint64_t key = ln_key(vm, o);
    return key == in->head->first->g.key && key != LN_NO_KEY ? in->head->first : ln_seek_near(vm, o, in, key);
}
LN_LEAF_STORE LView *ln_seek(uint32_t o, LGroup *in, uint64_t key) { LN_VM; return LIKELY((uint8_t)key == CELL_OBJECT) ? ln_seek_near(vm, o, in, key) : ln_seek_kind(o, in); }
/* The view for the current shape of `o`. */
#define LN_KEY(o) (LIKELY(TAG(o) == 0) ? LH(o) & LMASK : 1u)
LN_IN LView *ln_look(VmState *vm, const uint8_t *cage, uint32_t o, const LFront *head, LGroup *in) {
    uint64_t key = LN_KEY(o);
    LView *w = head->first;
    return LIKELY(key == w->g.key) ? w : ln_seek(o, in, key);
}
LN_LEAF_STORE LView *ln_again(uint32_t o, LGroup *in) { LN_VM; return ln_look(vm, cage, o, in->head, in); }
/* The same for a group with planned fields. An exact view that `g` holds still is one while the object has its shape. */
LN_LEAF_STORE LView *ln_again_planned(uint32_t o, LGroup *in) { LN_VM; return ln_marked(ln_look(vm, cage, o, in->head, in)); }
LN_LEAF_STORE LView *ln_planned(uint32_t o, LGroup *in) {
    LN_VM;
    uint64_t key = LN_KEY(o);
    LView *w = in->first;
    if (LIKELY(w->g.key == key)) return w->marked;
    w = (LView *)&ln_arena[LN_WAY(in, key)];
    if (UNLIKELY(w->g.key != key) || UNLIKELY(in->turn.left == 0)) return ln_again_planned(o, in);
    in->turn.left--;
    return w->marked;
}
#define LN_SAME(o, g) (LN_EXACT(g) && LIKELY((uint32_t)(LH(o) >> 32) == (uint32_t)((g)->of >> 32)))
#define LN_EXACT_HIT(o, b, exact) (LIKELY(TAG(o) == 0) && ((b) = ln_cell(cage, (o)), LIKELY((((LHead *)(b))->v & LMASK) == (exact))))
#define LN_SAME_EXACT(o, b, g, exact) (LN_EXACT(g) && ((b) = ln_cell(cage, (o)), LIKELY((((LHead *)(b))->v & LMASK) == (exact))))

/* Like `ln_peek` and `ln_poke`, for a view that does not know the field. `field` is its number above its name. The view
 * is right for the current shape of `o` unless it is `ln_nothing`. */
LN_LEAF_STORE uint32_t ln_peek_out(uint32_t o, LView *w, uint32_t field) {
    LN_VM;
    uint32_t v = ln_read(vm, o, ln_tag(w->of == LN_NO_KEY ? ln_key(vm, o) : w->of, (uint16_t)field));
    return v != SV_EMPTY ? v : ln_away_at(vm, o, (uint16_t)field, 0);
}
LN_LEAF_STORE uint32_t ln_peek_in(uint32_t o, LView *w, uint32_t field) {
    LN_VM;
    uint64_t tag = ln_tag(w->of, (uint16_t)field);
    const LProp *p = ln_prop(tag);
    if (UNLIKELY(p->tag != tag)) {
        uint32_t v = ln_away_at(vm, o, (uint16_t)field, 0);
        if (LIKELY(v != SV_EMPTY)) {
            if (w->of != LN_NO_KEY && w->g.key == (LH(o) & LMASK)) {
                LN_PART(w, field >> 16) = (LPart){ 0, LN_AWAY_TAG((uint32_t)(LN_AWAY(o, (uint16_t)field) - ln_aways), 0u, (uint16_t)field) };
                ln_hold(&w->g);
            }
            return v;
        }
        return ln_peek_out(o, w, field);
    }
    ln_part_is(w, field >> 16, p);
    return ln_known(cage, o, p);
}
LN_LEAF_STORE uint32_t ln_peek_in_method(uint32_t o, LView *w, uint32_t field) {
    LN_VM;
    uint32_t v = ln_away_at(vm, o, (uint16_t)field, 1);
    if (LIKELY(v != SV_EMPTY)) {
        if (w->of != LN_NO_KEY && w->g.key == (LH(o) & LMASK)) {
            LN_PART(w, field >> 16) = (LPart){ 0, LN_AWAY_TAG((uint32_t)(LN_AWAY(o, (uint16_t)field) - ln_aways), 1u, (uint16_t)field) };
            ln_hold(&w->g);
        }
        return v;
    }
    return ln_peek_in(o, w, field);
}
LN_LEAF_STORE uint32_t ln_part_miss(uint32_t o, LView *w, uint32_t field) {
    LN_VM;
    uint32_t v = ln_resolve_in(vm, cage, o, w->of, LN_PART(w, field >> 16).val);
    return LIKELY(v != SV_EMPTY) ? v : ln_peek_in(o, w, field);
}
LN_LEAF_STORE uint32_t ln_part_miss_method(uint32_t o, LView *w, uint32_t field) {
    LN_VM;
    uint32_t v = ln_resolve_in(vm, cage, o, w->of, LN_PART(w, field >> 16).val);
    return LIKELY(v != SV_EMPTY) ? v : ln_peek_in_method(o, w, field);
}
/* The same for the function that part `k` asks for. */
LN_LEAF_STORE uint32_t ln_near(uint32_t o, LView *w, uint32_t k, uint64_t want) {
    LN_VM;
    LPart part;
    if (w->of == LN_NO_KEY) return SV_EMPTY;
    ln_ask(vm, w, &part, w->of, want);
    LN_PART(w, k) = part;
    return ln_member(vm, cage, o, &part, LN_WANT(want));
}
LN_LEAF_STORE int ln_poke_in(uint32_t o, uint32_t v, LView *w, uint32_t field) {
    LN_VM;
    const LPut *p = ln_known_store(vm, o, (uint16_t)field);
    if (p == NULL) return 0;
    if (w->g.key == (LH(o) & LMASK)) ln_part_takes(w, field >> 16, p);
    return ln_poke_at(vm, o, v, p);
}
LN_LEAF_STORE int ln_part_put(uint32_t o, uint32_t x, LView *w, uint32_t field) {
    LN_VM;
    uint32_t k = field >> 16, f = LN_PART(w, k).off, to = LN_PART(w, k).val;
    if (LIKELY(f != 0)) {
        LF(o + f) = x;
        ln_remember(vm, o);
        if (UNLIKELY(to != 0)) { LH(o) = (uint32_t)LH(o) | ((uint64_t)to << 32); return 2; }
        return 1;
    }
    return ln_poke_in(o, x, w, field) ? 2 : 0;
}
/* Stores that added consecutive slots to an object of shape `key`, and its shape after them. */
typedef struct { LGuard g; uint32_t off, last; } LRun;
LN_NI void ln_run_learn(LRun *run, uint64_t key, const LSite *c, uint32_t n) {
    uint64_t at = key;
    for (uint32_t i = 0; i < n; i++) {
        if (c[i].g.key != at || c[i].next == 0 || c[i].off != c[0].off + i * 4u) return;
        at = (uint32_t)at | ((uint64_t)c[i].next << 32);
    }
    run->g.key = key; run->off = c[0].off; run->last = (uint32_t)(at >> 32);
    ln_hold(&run->g);
}
/* Fresh literals and closures are written by slot. */
LN_IN void ln_store(VmState *vm, uint8_t *cage, uint32_t o, uint32_t off, uint32_t v) {
    LF(o + off) = v;
    if (UNLIKELY(!ln_young(vm, o))) ln_wb(vm, o, LH(o), v);
}
/* Cells of module variables live in old space, so test young and remembered together without a cold hop. */
LN_IN void ln_store_cell(VmState *vm, uint8_t *cage, uint32_t o, uint32_t v) {
    LF(o + 8u) = v;
    ln_wb(vm, o, LH(o), v);
}
LN_IN void ln_capture(VmState *vm, uint8_t *cage, uint32_t o, uint32_t off, uint32_t v) {
    LC(o + off) = v;
    if (UNLIKELY(!ln_young(vm, o))) ln_wb(vm, o, LH(o), v);
}
/* A variable `off` bytes into the elements of such an array, which has no holes there. */
LN_IN uint32_t ln_variable(const VmState *vm, const uint8_t *cage, uint32_t o, uint32_t off) {
    if (LN_STRESS && ((LH(o) & UINT64_C(0xffff00ff)) != (CELL_ARRAY | (1u << 16)) || off / 4u >= LF(LF(o + OFF_ARR_STORAGE) + OFF_SVA_LEN))) __builtin_trap();
    return LF(LC(o + OFF_ARR_STORAGE) + OFF_SVA_SLOTS + off);
}
LN_IN int ln_set_variable(VmState *vm, uint8_t *cage, uint32_t o, uint32_t off, uint32_t v) {
    if (UNLIKELY(o == SV_UNDEFINED)) return 0;
    uint32_t st = LC(o + OFF_ARR_STORAGE);
    LF(st + OFF_SVA_SLOTS + off) = v;
    ln_wb(vm, st, LH(st), v);
    return 1;
}
LN_COLD uint32_t ln_own_slot(LRoot *top, uint32_t o, uint32_t slot, uint32_t v) {
    LN_VM;
    ENTER(); (void)ibex_slow_put_own_slot(vm, UNP(o), slot, UNP(v)); return ln_ret(vm, ETAG_UNDEFINED);
}

/* The site knows where in the cage the variable is while the global object keeps its shape. */
LN_IN uint32_t ln_global(VmState *vm, const uint8_t *cage, const LSite *c) { return LIKELY((LH(vm->global_obj) & LMASK) == c->g.key) ? LF(c->off) : SV_EMPTY; }
LN_COLD uint32_t ln_gget(LRoot *top, LSite *c) {
    LN_VM;
    uint32_t g = vm->global_obj, shape = (uint32_t)(LH(g) >> 32), far = LF(g + 8u);
    /* `next` is that shape, and `val` the place in the object or, with LN_FAR, behind it. */
    if (c->next == shape) {
        uint32_t cell = c->val & LN_FAR ? far : g, at = cell + (c->val & ~LN_FAR);
        if (!ln_young(vm, g) && !ln_young(vm, cell)) { c->g.key = LH(g) & LMASK; c->off = at; ln_hold(&c->g); }
        if (LF(at) != SV_EMPTY) return LF(at);
    }
    ENTER();
    Pic4 *pic = ln_pic(vm, c);
    pic->entries[0].shape_id = 0;
    uint64_t r = ibex_slow_get_global_by_id(vm, PTAG_OBJECT | (uint64_t)g, c->atom, pic), h = LH(vm->global_obj);
    const PicEntry *e = &pic->entries[0];
    if (vm->status == DISPATCH_OK && e->shape_id == (uint32_t)(h >> 32)) {
        uint32_t k = e->kind_epoch & 0xffu, slot = e->slot;
        if (k == PIC_OWN_OVERFLOW || (k == PIC_OWN_INLINE && slot < (uint16_t)(h >> 16))) { c->next = e->shape_id; c->val = (k == PIC_OWN_OVERFLOW ? LN_FAR : 0) + 16u + slot * 4u; }
    }
    return ln_ret(vm, r);
}
