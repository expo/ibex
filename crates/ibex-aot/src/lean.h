/* Runtime half of the compact calling convention (`lean.rs`).
 * Values are 32-bit SmallValues in C locals. SV_EMPTY as a result means an exception: the slot value
 * never leaves a finished literal or constructor. Values live across a call sit in a root slot. */
#if defined(__APPLE__) || defined(__linux__)
#include <pthread.h>
#endif
#define LN_NI static __attribute__((noinline))
#define LN_COLD static __attribute__((noinline, cold))
#define LN_IN static __attribute__((always_inline)) inline
#define LIKELY(x) __builtin_expect(!!(x), 1)
#define UNLIKELY(x) __builtin_expect(!!(x), 0)

/* Distinct struct types let clang keep header checks and root slots across field stores. So LH only
 * reaches the header at the start of a cell, LF only the fields behind it, and LW two fields at once. */
typedef struct { uint32_t v; } LRoot;
typedef struct { uint32_t v; } LField;
typedef struct { uint64_t v; } LHead;
typedef struct { uint64_t v; } __attribute__((may_alias)) LWide;
#define LH(o) (((LHead *)(cage + (uint32_t)(o)))->v)
#define LF(o) (((LField *)(cage + (uint32_t)(o)))->v)
#define LW(o) (((LWide *)(cage + (uint32_t)(o)))->v)
#define TAG(v) ((v) & 7u)
/* Kind, inline capacity and shape, without the flag byte. */
#define LMASK UINT64_C(0xffffffffffff00ff)

/* One access site. `next` is the shape after an adding store. */
typedef struct { uint64_t key; uint32_t off, next, epoch, atom; uint16_t fn, ic; uint32_t tries; } LSite;
/* What sites with several shapes share. `kind` is a PIC kind and `base` the object with the slot.
 * Shapes that do not settle a lookup stay out: dictionaries change in place, and all iterators share one. */
typedef struct { uint64_t key; uint32_t atom, off, base, epoch, kind; } LProp;
extern uint32_t ibex_aot_ambiguous_shape(VmState *vm, uint32_t shape);
static LProp ln_props[1024];
typedef uint32_t (*LFn)(VmState *vm, LRoot *S, uint32_t cl, uint32_t tv, uint32_t a0, uint32_t a1, uint32_t a2, uint32_t a3);
typedef struct { LFn fn; uint16_t params, flags, rest; } LEntry;
static const LEntry ln_tab[LN_FUNCS];

LN_COLD uint32_t ln_box_slow(VmState *vm, double d) { uint32_t v = ibex_slow_box_double(vm, d); return vm->status == DISPATCH_OK ? v : SV_EMPTY; }
/* Pack a result. Only a number can collect, and nothing else is in flight then. */
LN_IN uint32_t ln_pack(VmState *vm, uint64_t v) {
    uint32_t sv;
    if (LIKELY(try_pack_sv_fast(vm, vm->cage_base, v, &sv))) return sv;
    return ln_box_slow(vm, u64_to_f64(v));
}
LN_IN uint32_t ln_ret(VmState *vm, uint64_t v) {
    if (UNLIKELY(vm->status != DISPATCH_OK)) return SV_EMPTY;
    return ln_pack(vm, v);
}
#define UNP(v) unpack_sv(vm->cage_base, (v))
#define ENTER() (vm->lean_sp = &top->v)
/* A position follows the current closure root. An entry instead names the physical frame.
 * `compact_frames` reads both. The collector skips marks and updates the closure. */
#define LN_MARK(n, entry) (((n) * 2u + (entry) + 32u) << 3 | STAG_IMMEDIATE)

LN_COLD uint32_t ln_overflow(VmState *vm, LRoot *top) { ENTER(); (void)ibex_slow_stack_overflow(vm); return SV_EMPTY; }
#define LN_STACK_FULL(S) UNLIKELY(&(S)->v > vm->lean_end || (uintptr_t)__builtin_frame_address(0) < vm->lean_limit)

LN_IN Pic4 *ln_pic(VmState *vm, const LSite *c) {
    if (UNLIKELY(vm->funcs[c->fn].code == NULL)) (void)ibex_slow_verify_fn(vm, c->fn);
    return &vm->funcs[c->fn].ics[c->ic];
}
LN_IN const PicEntry *ln_entry(const Pic4 *pic, uint32_t shape) {
    for (int i = 0; i < 4; i++) if (pic->entries[i].shape_id == shape) return &pic->entries[i];
    return NULL;
}
/* Replace a filled site rarely, so that several shapes do not fight over it. */
LN_IN void ln_fill(LSite *c, uint64_t h, const Pic4 *pic, int put, uint32_t epoch) {
    if ((uint8_t)h != CELL_OBJECT || (c->key != 0 && (++c->tries & 63u) != 0)) return;
    const PicEntry *e = ln_entry(pic, (uint32_t)(h >> 32));
    if (e == NULL || e->slot >= ((uint32_t)h >> 16)) return;
    uint32_t kind = e->kind_epoch & 0xffu;
    if (kind == PIC_OWN_INLINE) c->next = 0;
    else if (put && kind == PIC_ADD_INLINE && (e->kind_epoch >> 8) == (epoch & 0xffffffu)) c->next = e->aux_u32;
    else return;
    c->epoch = epoch; c->off = OFF_OBJ_SLOTS + e->slot * 4u; c->key = h & LMASK;
}

/* The shared entry of a receiver. Unmodified strings, arrays, functions and collections have one key per kind.
 * The runtime does not cache what an object has without a slot, such as the `name` of a function. */
LN_IN uint64_t ln_key(const VmState *vm, uint32_t o) {
    const uint8_t *cage = vm->cage_base;
    uint32_t shape = 0;
    if (LIKELY(TAG(o) == 0)) {
        uint64_t h = LH(o);
        if (LIKELY((uint8_t)h == CELL_OBJECT)) return h & LMASK;
        switch ((uint8_t)h) {
        case CELL_ARRAY: if (LF(o + OFF_ARR_PROPS) == 0 && LF(o + OFF_ARR_PROTO) == vm->array_proto) shape = SYNTH_SHAPE_ARRAY; break;
        case CELL_CLOSURE:
            /* The table has no async functions and generators, which have another prototype. */
            if (LF(o + OFF_CL_MOD_ID) != vm->cur_module_id || ln_tab[h >> 32].fn == NULL) break;
            /* fall through */
        case CELL_NATIVE_FN: if (LF(o + OFF_NF_PROPS) == 0 && LF(o + OFF_NF_PROTO) == vm->function_proto) shape = SYNTH_SHAPE_FUNCTION; break;
        case CELL_MAP: if (LF(o + 16u) == 0 && LF(o + 8u) == vm->map_proto && vm->map_proto) shape = SYNTH_SHAPE_MAP; break;
        case CELL_SET: if (LF(o + 16u) == 0 && LF(o + 8u) == vm->set_proto && vm->set_proto) shape = SYNTH_SHAPE_SET; break;
        case CELL_REGEXP: if (LF(o + OFF_RE_PROPS) == 0 && LF(o + OFF_RE_PROTO) == vm->regexp_proto && vm->regexp_proto) shape = SYNTH_SHAPE_REGEXP; break;
        case CELL_WEAKMAP: if (LF(o + 16u) == 0 && LF(o + 8u) == vm->weakmap_proto && vm->weakmap_proto) shape = SYNTH_SHAPE_WEAKMAP; break;
        default: break;
        }
    } else if (TAG(o) == STAG_STRING) shape = SYNTH_SHAPE_STRING;
    else if (TAG(o) == STAG_SMI || TAG(o) == STAG_BOXED_DOUBLE) shape = SYNTH_SHAPE_NUMBER;
    return (uint64_t)shape << 32;
}
LN_IN LProp *ln_prop(uint64_t key, uint32_t atom) { return &ln_props[((uint32_t)(key >> 32) * 0x9e3779b1u ^ atom * 0x85ebca6bu) >> 22]; }
LN_IN void ln_share(VmState *vm, uint32_t atom, uint64_t key, const Pic4 *pic) {
    const PicEntry *e = key == 0 ? NULL : ln_entry(pic, (uint32_t)(key >> 32));
    PicEntry far;
    if (e == NULL) {
        /* A site with many shapes keeps them in the shared table of the interpreter. */
        uint32_t shape = (uint32_t)(key >> 32), name = (vm->cur_module_id << 16) | atom;
        const MegaGetEntry *m = &vm->mega_get[((shape * 2654435761u) ^ (name * 40503u)) & 4094u];
        if (m->shape_id != shape || m->mod_key != name) m++;
        if (key == 0 || m->shape_id != shape || m->mod_key != name) return;
        far = (PicEntry){ .shape_id = shape, .slot = m->slot, .aux_u32 = m->aux_u32, .kind_epoch = m->kind_epoch };
        e = &far;
    }
    uint32_t kind = e->kind_epoch & 0xffu, slot = e->slot, base = e->aux_u32, cap = (uint32_t)key >> 16;
    if (e == &far && kind != PIC_OWN_INLINE && kind != PIC_OWN_OVERFLOW && base - vm->nursery_start < vm->nursery_size) return;
    if (kind == PIC_OWN_INLINE) { if (slot >= cap) return; }
    else if (kind == PIC_OWN_OVERFLOW) { slot += base; if (slot < cap) return; slot -= cap; }
    else if (kind == PIC_OWN_GETTER) { base = slot >= cap; if (base) slot -= cap; }
    else if ((kind != PIC_PROTO_INLINE && kind != PIC_PROTO_OVERFLOW && kind != PIC_ABSENT) || (e->kind_epoch >> 8) != (vm->proto_epoch & 0xffffffu)) return;
    /* Each site pays for its own walk of a long chain, so its result must stay in the cache of that site. */
    else if (UNLIKELY(vm->lean_deep_chain)) return;
    if ((uint8_t)key == CELL_OBJECT && ibex_aot_ambiguous_shape(vm, (uint32_t)(key >> 32))) return;
    *ln_prop(key, atom) = (LProp){ key, atom, OFF_OBJ_SLOTS + slot * 4u, base, vm->proto_epoch, kind };
}
LN_IN uint32_t ln_overflow_slot(const uint8_t *cage, uint32_t o, uint32_t off) {
    uint32_t ov = LF(o + OFF_OBJ_OVERFLOW);
    return ov != 0 && (off - OFF_OBJ_SLOTS) >> 2 < LF(ov + OFF_SVA_LEN) ? LF(ov + OFF_SVA_SLOTS + off - OFF_OBJ_SLOTS) : SV_EMPTY;
}
/* SV_EMPTY is a miss, and a getter comes back in `get`. */
LN_IN uint32_t ln_shared(VmState *vm, uint32_t o, LSite *c, uint32_t *get) {
    uint32_t atom = c->atom;
    const uint8_t *cage = vm->cage_base;
    uint64_t key = ln_key(vm, o);
    const LProp *p = ln_prop(key, atom);
    if (UNLIKELY(key != p->key) || UNLIKELY(p->atom != atom) || key == 0) return SV_EMPTY;
    /* @ref LLP 0024#242-property-access — skipping a new local entry changes
     * whether this site pays for a later long prototype walk. */
    const Pic4 *ics = vm->funcs[c->fn].ics;
    if (!ics || (!ics[c->ic].entries[3].shape_id && !ln_entry(ics + c->ic, (uint32_t)(key >> 32)))) return SV_EMPTY;
    if (p->kind == PIC_OWN_INLINE) {
        if (c->key == 0 || (++c->tries & 63u) == 0) { c->off = p->off; c->key = key; }
        return LF(o + p->off);
    }
    if (p->kind == PIC_OWN_OVERFLOW) return ln_overflow_slot(cage, o, p->off);
    if (p->kind == PIC_OWN_GETTER) {
        uint32_t pair = p->base ? ln_overflow_slot(cage, o, p->off) : LF(o + p->off);
        uint32_t f = TAG(pair) == STAG_CELL ? LF((pair & ~7u) + 16u) : SV_EMPTY;
        /* Fuel for a native getter depends on whether this site has seen it, so that takes the slow path. */
        if (f == SV_UNDEFINED || (TAG(f) == 0 && (uint8_t)LH(f) == CELL_CLOSURE)) *get = f;
        return SV_EMPTY;
    }
    if (UNLIKELY(p->epoch != vm->proto_epoch)) return SV_EMPTY;
    if (p->kind == PIC_ABSENT) return SV_UNDEFINED;
    return p->kind == PIC_PROTO_INLINE ? LF(p->base + p->off) : ln_overflow_slot(cage, p->base, p->off);
}
LN_NI uint32_t ln_calln(VmState *vm, LRoot *top, uint32_t cv, uint32_t tv, const uint32_t *args, uint32_t argc);
/* Call an accessor or a method that the runtime has found. */
LN_NI uint32_t ln_call_wide(VmState *vm, uint64_t cv, uint64_t tv, const uint64_t *args, uint32_t argc) {
    uint64_t ret = ETAG_UNDEFINED;
    CallFrame *fp = vm->fp;
    int32_t st = ibex_aot_compact_call_noleaf(vm, fp, cv, tv, args, (uint64_t)argc << 48, &ret);
    vm->fp = fp; vm->record_box_floor = 0;
    if (UNLIKELY(st != DISPATCH_OK)) { if (vm->status == DISPATCH_OK) vm->status = st; return SV_EMPTY; }
    return ln_pack(vm, ret);
}
LN_NI uint32_t ln_get_slow(VmState *vm, LRoot *top, uint32_t o, LSite *c, uint32_t get) {
    if (get == SV_UNDEFINED) return get;
    /* A function that only reads properties does not check the stack itself. */
    if (get != SV_EMPTY) return LN_STACK_FULL(top) ? ln_overflow(vm, top) : ln_calln(vm, top, get, o, NULL, 0);
    ENTER();
    uint8_t *cage = vm->cage_base;
    Pic4 *pic = ln_pic(vm, c);
    uint64_t key = ln_key(vm, o);
    uint64_t ov = UNP(o), r = ETAG_UNDEFINED, h = TAG(o) == 0 ? LH(o) : 0;
    if ((uint8_t)h == CELL_OBJECT) {
        const PicEntry *e = ln_entry(pic, (uint32_t)(h >> 32));
        if (e != NULL && (e->kind_epoch & 0xffu) == PIC_OWN_INLINE && e->slot < (uint16_t)(h >> 16)) {
            ln_fill(c, h, pic, 0, 0); ln_share(vm, c->atom, key, pic);
            return LF(o + OFF_OBJ_SLOTS + e->slot * 4u);
        }
    }
    int found = ibex_aot_compact_get_by_id(vm, cage, ov, (uint16_t)c->atom, pic, &r);
    if (found == 2) { ln_share(vm, c->atom, key, pic); return LN_STACK_FULL(top) ? ln_overflow(vm, top) : ln_calln(vm, top, (uint32_t)r, o, NULL, 0); }
    if (found != 1) {
        uint64_t getter = 0;
        r = ibex_slow_get_by_id_dispatch(vm, ov, c->atom, pic, &getter);
        if (vm->status != DISPATCH_OK) return SV_EMPTY;
        if (getter != 0) { ln_share(vm, c->atom, key, pic); return ln_call_wide(vm, getter, ov, NULL, 0); }
        ln_fill(c, h, pic, 0, 0);
    }
    ln_share(vm, c->atom, key, pic);
    return ln_pack(vm, r);
}
LN_NI uint32_t ln_get(VmState *vm, LRoot *top, uint32_t o, LSite *c) {
    uint32_t get = SV_EMPTY, v = ln_shared(vm, o, c, &get);
    if (LIKELY(v != SV_EMPTY)) return v;
    return ln_get_slow(vm, top, o, c, get);
}
LN_IN int ln_hit(const uint8_t *cage, uint32_t o, const LSite *c) {
    return LIKELY(TAG(o) == 0) && LIKELY((LH(o) & LMASK) == c->key);
}

LN_IN void ln_wb(VmState *vm, uint32_t o, uint64_t h, uint32_t v) {
    if (UNLIKELY(o - vm->nursery_start >= vm->nursery_size) && ((0x2fu >> TAG(v)) & 1u)
        && (v & ~7u) - vm->nursery_start < vm->nursery_size && !(h & FLAG_REMEMBERED))
        ibex_slow_write_barrier(vm, o);
}
/* Store to a cached own slot, or add the cached property. */
LN_IN int ln_put_hit(VmState *vm, uint8_t *cage, uint32_t o, uint32_t v, const LSite *c) {
    if (UNLIKELY(TAG(o) != 0)) return 0;
    uint64_t h = LH(o);
    if (UNLIKELY((h & LMASK) != c->key)) return 0;
    if (c->next != 0) {
        if (UNLIKELY(c->epoch != vm->proto_epoch)) return 0;
        LH(o) = (uint32_t)h | ((uint64_t)c->next << 32);
    }
    LF(o + c->off) = v;
    ln_wb(vm, o, h, v);
    return 1;
}
LN_NI uint32_t ln_put(VmState *vm, LRoot *top, uint32_t o, uint32_t v, LSite *c) {
    ENTER();
    uint8_t *cage = vm->cage_base;
    Pic4 *pic = ln_pic(vm, c);
    uint64_t ov = UNP(o), vv = UNP(v), h = TAG(o) == 0 ? LH(o) : 0;
    if (!ibex_aot_compact_put_by_id(vm, cage, ov, vv, c->atom, pic)) {
        uint64_t setter = 0;
        (void)ibex_slow_put_by_id_dispatch(vm, ov, vv, c->atom, pic, &setter);
        if (vm->status != DISPATCH_OK) return SV_EMPTY;
        if (setter != 0) return ln_call_wide(vm, setter, ov, &vv, 1);
    }
    ln_fill(c, h, pic, 1, vm->proto_epoch);
    return SV_UNDEFINED;
}
/* The runtime runs a setter behind a global name itself, which is one tick less. */
LN_NI uint32_t ln_put_global(VmState *vm, LRoot *top, uint32_t v, LSite *c) {
    ENTER();
    Pic4 *pic = ln_pic(vm, c);
    uint64_t ov = UNP(vm->global_obj), vv = UNP(v);
    if (!ibex_aot_compact_put_by_id(vm, vm->cage_base, ov, vv, c->atom, pic)) (void)ibex_slow_put_by_id_dispatch(vm, ov, vv, c->atom, pic, NULL);
    return ln_ret(vm, ETAG_UNDEFINED);
}
/* The shape of a group of fields. The offset of each field that is an own inline slot follows. */
typedef struct { uint64_t key; uint32_t fields, tries; } LShape;
LN_IN int ln_check(const uint8_t *cage, uint32_t o, uint64_t key) { return LIKELY(TAG(o) == 0) && LIKELY((LH(o) & LMASK) == key); }
LN_IN void ln_learn(LShape *s, uint32_t field, uint64_t key, const LSite *c) {
    if (key == 0 || c->key != key || c->next != 0) return;
    uint32_t *off = (uint32_t *)(s + 1);
    if (s->key != key) {
        if (s->key != 0 && (++s->tries & 63u) != 0) return;
        for (uint32_t i = 0; i < s->fields; i++) off[i] = 0;
        s->key = key;
    }
    off[field] = c->off;
}
LN_NI uint32_t ln_get_in(VmState *vm, LRoot *top, uint32_t o, LSite *c, LShape *s, uint32_t field) {
    const uint8_t *cage = vm->cage_base;
    uint64_t key = TAG(o) == 0 ? LH(o) & LMASK : 0;
    uint32_t v = key != 0 && key == c->key ? LF(o + c->off) : ln_get(vm, top, o, c);
    if (v != SV_EMPTY) ln_learn(s, field, key, c);
    return v;
}
LN_NI uint32_t ln_put_in(VmState *vm, LRoot *top, uint32_t o, uint32_t v, LSite *c, LShape *s, uint32_t field) {
    const uint8_t *cage = vm->cage_base;
    uint64_t key = TAG(o) == 0 ? LH(o) & LMASK : 0;
    uint32_t r = ln_put(vm, top, o, v, c);
    if (r != SV_EMPTY) ln_learn(s, field, key, c);
    return r;
}
/* Put an old object on the list of the collector before several stores. */
LN_IN void ln_remember(VmState *vm, uint32_t o) {
    const uint8_t *cage = vm->cage_base;
    if (UNLIKELY(o - vm->nursery_start >= vm->nursery_size) && TAG(o) == 0 && !(LH(o) & FLAG_REMEMBERED)) ibex_slow_write_barrier(vm, o);
}
/* Stores that added consecutive slots to an object of shape `key`, and its shape after them. */
typedef struct { uint64_t key; uint32_t off, last, epoch; } LRun;
LN_NI void ln_run_learn(VmState *vm, LRun *run, uint64_t key, const LSite *c, uint32_t n) {
    uint64_t at = key;
    if (key == 0) return;
    for (uint32_t i = 0; i < n; i++) {
        if (c[i].key != at || c[i].next == 0 || c[i].epoch != vm->proto_epoch || c[i].off != c[0].off + i * 4u) return;
        at = (uint32_t)at | ((uint64_t)c[i].next << 32);
    }
    *run = (LRun){ key, c[0].off, (uint32_t)(at >> 32), vm->proto_epoch };
}
/* Fresh literals and closures are written by slot. */
LN_IN void ln_store(VmState *vm, uint8_t *cage, uint32_t o, uint32_t off, uint32_t v) {
    LF(o + off) = v;
    if (UNLIKELY(o - vm->nursery_start >= vm->nursery_size)) ln_wb(vm, o, LH(o), v);
}
LN_COLD uint32_t ln_own_slot(VmState *vm, LRoot *top, uint32_t o, uint32_t slot, uint32_t v) {
    ENTER(); (void)ibex_slow_put_own_slot(vm, UNP(o), slot, UNP(v)); return ln_ret(vm, ETAG_UNDEFINED);
}

LN_IN uint32_t ln_global(VmState *vm, const uint8_t *cage, const LSite *c) {
    uint32_t g = vm->global_obj;
    if (UNLIKELY((LH(g) & LMASK) != c->key)) return SV_EMPTY;
    return LF((c->next ? LF(g + 8u) : g) + c->off);
}
LN_NI uint32_t ln_gget(VmState *vm, LRoot *top, LSite *c) {
    ENTER();
    uint8_t *cage = vm->cage_base;
    Pic4 *pic = ln_pic(vm, c);
    pic->entries[0].shape_id = 0;
    uint64_t r = ibex_slow_get_global_by_id(vm, PTAG_OBJECT | (uint64_t)vm->global_obj, c->atom, pic), h = LH(vm->global_obj);
    const PicEntry *e = &pic->entries[0];
    if (vm->status == DISPATCH_OK && e->shape_id == (uint32_t)(h >> 32)) {
        uint32_t k = e->kind_epoch & 0xffu, slot = e->slot;
        if (k == PIC_OWN_INLINE && slot < (uint16_t)(h >> 16)) { c->next = 0; c->key = h & LMASK; }
        else if (k == PIC_OWN_OVERFLOW && LF(vm->global_obj + 8u) != 0) { c->next = 1; c->key = h & LMASK; }
        else return ln_ret(vm, r);
        c->off = 16u + slot * 4u;
    }
    return ln_ret(vm, r);
}

/* Elements. SV_EMPTY means the fast path missed. */
LN_IN uint32_t ln_elem(const uint8_t *cage, uint32_t o, uint32_t i) {
    if (UNLIKELY(TAG(o) != 0)) return SV_EMPTY;
    uint64_t h = LH(o);
    if (UNLIKELY((uint8_t)h != CELL_ARRAY || i >= (uint32_t)(h >> 32) || (uint16_t)(h >> 16) == 0)) return SV_EMPTY;
    uint32_t st = LF(o + OFF_ARR_STORAGE);
    if (UNLIKELY(st == 0 || i >= LF(st + OFF_SVA_LEN))) return SV_EMPTY;
    return LF(st + OFF_SVA_SLOTS + i * 4u);
}
LN_IN uint32_t ln_at(const uint8_t *cage, uint32_t o, uint32_t k) {
    if (UNLIKELY((k & 0x80000007u) != STAG_SMI)) return SV_EMPTY;
    return ln_elem(cage, o, k >> 3);
}
LN_NI const ByValEntry *ln_lookup_slow(VmState *vm, const ByValEntry *t, uint32_t shape, uint32_t k) { return inline_by_val_lookup_2way(vm, vm->cage_base, t, shape, k); }
/* An interned key is the very string of its entry, and it holds its hash. */
LN_IN const ByValEntry *ln_lookup(VmState *vm, const ByValEntry *t, uint32_t shape, uint32_t k) {
    const uint8_t *cage = vm->cage_base;
    uint32_t hash = LF(k + 8u);
    if (LIKELY(hash != 0 && !(LH(k) & FLAG_TWO_BYTE))) {
        const ByValEntry *e = &t[((shape * 2654435761u) ^ (hash * 40503u)) & 4094u];
        if (LIKELY(e->shape_id == shape && e->key_str == k)) return e;
        if (e[1].shape_id == shape && e[1].key_str == k) return e + 1;
    }
    return ln_lookup_slow(vm, t, shape, k);
}
/* The cached property of a plain object under a string key. */
LN_IN const ByValEntry *ln_named(VmState *vm, uint32_t o, uint32_t k) {
    uint8_t *cage = vm->cage_base;
    if (TAG(k) != STAG_STRING || TAG(o) != 0 || (uint8_t)LH(o) != CELL_OBJECT) return NULL;
    return ln_lookup(vm, vm->by_val_get, (uint32_t)(LH(o) >> 32), k & ~7u);
}
LN_NI uint32_t ln_gbv_slow(VmState *vm, LRoot *top, uint32_t o, uint32_t k) {
    ENTER();
    uint64_t ov = UNP(o), kv = UNP(k), r;
    if (ibex_aot_compact_get_by_val(vm, vm->cage_base, ov, kv, &r)) return ln_pack(vm, r);
    return ln_ret(vm, ibex_slow_get_by_val(vm, ov, kv));
}
LN_NI uint32_t ln_box(VmState *vm, LRoot *top, double r);
LN_NI uint32_t ln_gbv(VmState *vm, LRoot *top, uint32_t o, uint32_t k) {
    const uint8_t *cage = vm->cage_base;
    if ((k & 0x80000007u) == STAG_SMI) {
        uint32_t i = k >> 3, st, units, bytes;
        const uint8_t *data;
        uint64_t w;
        if (TAG(o) == STAG_STRING) {
            uint32_t s = o - STAG_STRING;
            if (!(LH(s) & FLAG_TWO_BYTE) && str_raw_view(vm, cage, cage + s, (uint32_t)LH(s), &data, &units, &bytes) && i < units && data[i] < 128u && vm->ascii_chars[data[i]] != 0)
                return vm->ascii_chars[data[i]] | STAG_STRING;
        } else if (TAG(o) == 0) {
            uint64_t h = LH(o);
            int hit = 0;
            if (i < h >> 32) {
                if ((uint8_t)h == CELL_TYPED_ARRAY) hit = inline_ta_get(vm, cage, cage + o, (uint32_t)h, i, &w);
                else if ((uint8_t)h == CELL_ARRAY && ((uint32_t)h >> 16) == 0 && (st = LF(o + OFF_ARR_STORAGE)) != 0 && i < LF(st + OFF_SVA_LEN)) { w = f64_to_u64(u64_to_f64(LW(st + 16u + i * 8u))); hit = 1; }
            }
            uint32_t v;
            if (hit) return LIKELY(try_pack_sv_fast(vm, vm->cage_base, w, &v)) ? v : ln_box(vm, top, u64_to_f64(w));
        }
    }
    const ByValEntry *e = ln_named(vm, o, k);
    if (e != NULL) {
        uint32_t kind = e->slot_kind >> 24, slot = e->slot_kind & 0xffffffu;
        if (kind == PIC_OWN_INLINE && slot < ((uint32_t)LH(o) >> 16)) return LF(o + OFF_OBJ_SLOTS + slot * 4u);
        if (kind == PIC_OWN_INLINE) { uint32_t v = ln_overflow_slot(cage, o, OFF_OBJ_SLOTS + (slot - ((uint32_t)LH(o) >> 16)) * 4u); if (v != SV_EMPTY) return v; }
        if (kind == PIC_ABSENT) return SV_UNDEFINED;
    }
    return ln_gbv_slow(vm, top, o, k);
}
LN_IN int ln_append(VmState *vm, uint32_t o, uint32_t v) {
    uint8_t *cage = vm->cage_base;
    if (TAG(o) != 0) return 0;
    uint64_t h = LH(o);
    uint32_t n = (uint32_t)(h >> 32), st;
    if ((h & (UINT64_C(0xffff00ff) | FLAG_FROZEN)) != (CELL_ARRAY | (1u << 16)) || LF(o + OFF_ARR_PROPS) != 0
        || (st = LF(o + OFF_ARR_STORAGE)) == 0 || n >= (uint32_t)(LH(st) >> 32)) return 0;
    LF(st + OFF_SVA_SLOTS + n * 4u) = v;
    LF(st + OFF_SVA_LEN) = n + 1u;
    LH(o) = h + (UINT64_C(1) << 32);
    ln_wb(vm, st, LH(st), v);
    return 1;
}
/* Whether a new element cannot meet a setter in a prototype, and the length stays a small integer. */
LN_IN int ln_clean(const VmState *vm, uint32_t o) {
    const uint8_t *cage = vm->cage_base;
    return vm->array_push_clean_epoch == vm->proto_epoch && (uint8_t)LH(o) == CELL_ARRAY && LH(o) >> 32 < (1u << 28) - 256u && LF(o + OFF_ARR_PROTO) == vm->array_proto;
}
LN_NI uint32_t ln_pbv_slow(VmState *vm, LRoot *top, uint32_t o, uint32_t k, uint32_t v) {
    ENTER();
    uint64_t ov = UNP(o), kv = UNP(k), vv = UNP(v);
    if (ibex_aot_compact_put_by_val(vm, vm->cage_base, ov, kv, vv)) return SV_UNDEFINED;
    (void)ibex_slow_put_by_val(vm, ov, kv, vv);
    return ln_ret(vm, ETAG_UNDEFINED);
}
LN_NI uint32_t ln_pbv(VmState *vm, LRoot *top, uint32_t o, uint32_t k, uint32_t v) {
    uint8_t *cage = vm->cage_base;
    if (TAG(o) == 0 && (k & 0x80000007u) == STAG_SMI) {
        uint64_t h = LH(o); uint32_t st;
        if ((uint8_t)h == CELL_ARRAY && ((uint32_t)h >> 16) == 1u && !(h & 0xff00u & ~(uint64_t)FLAG_REMEMBERED) && k >> 3 < (uint32_t)(h >> 32)
            && (st = LF(o + OFF_ARR_STORAGE)) != 0 && k >> 3 < LF(st + OFF_SVA_LEN) && LF(st + OFF_SVA_SLOTS + (k >> 3) * 4u) != SV_EMPTY && !(LH(st) & FLAG_COW)) {
            LF(st + OFF_SVA_SLOTS + (k >> 3) * 4u) = v;
            ln_wb(vm, st, LH(st), v);
            return SV_UNDEFINED;
        }
    }
    if (TAG(k) == STAG_SMI && TAG(o) == 0 && k >> 3 == LH(o) >> 32 && ln_clean(vm, o) && ln_append(vm, o, v)) return SV_UNDEFINED;
    if (TAG(o) == 0 && TAG(k) == STAG_STRING && (LH(o) & (0xffu | FLAG_FROZEN)) == CELL_OBJECT) {
        uint64_t h = LH(o);
        const ByValEntry *e = ln_lookup(vm, vm->by_val_put, (uint32_t)(h >> 32), k & ~7u);
        uint32_t kind = e != NULL ? e->slot_kind >> 24 : 0, slot = e != NULL ? e->slot_kind & 0x7fffffu : 0;
        if (e != NULL && (kind == PIC_OWN_INLINE || kind == PIC_ADD_INLINE) && slot < ((uint32_t)h >> 16)) {
            LF(o + OFF_OBJ_SLOTS + slot * 4u) = v;
            if (kind == PIC_ADD_INLINE) LH(o) = (uint32_t)h | ((uint64_t)e->new_shape_id << 32);
            ln_wb(vm, o, h, v);
            return SV_UNDEFINED;
        }
    }
    return ln_pbv_slow(vm, top, o, k, v);
}
/* All of them, or nothing. */
LN_IN int ln_append_all(VmState *vm, uint32_t o, const uint32_t *v, uint32_t n) {
    uint8_t *cage = vm->cage_base;
    if (TAG(o) != 0 || !ln_clean(vm, o)) return 0;
    uint32_t st = LF(o + OFF_ARR_STORAGE), len = (uint32_t)(LH(o) >> 32), cap = st != 0 ? (uint32_t)(LH(st) >> 32) : 0;
    if (cap < len || cap - len < n || !ln_append(vm, o, v[0])) return 0;
    for (uint32_t i = 1; i < n; i++) (void)ln_append(vm, o, v[i]);
    return 1;
}
LN_NI uint32_t ln_push_slow(VmState *vm, LRoot *top, uint32_t o, uint32_t v) {
    ENTER();
    if (ibex_aot_try_array_push(vm, vm->cage_base, UNP(o), UNP(v))) return SV_UNDEFINED;
    (void)ibex_slow_array_push(vm, UNP(o), UNP(v));
    return ln_ret(vm, ETAG_UNDEFINED);
}
LN_NI uint32_t ln_push(VmState *vm, LRoot *top, uint32_t o, uint32_t v) {
    if (LIKELY(ln_append(vm, o, v))) return SV_UNDEFINED;
    return ln_push_slow(vm, top, o, v);
}
LN_IN uint32_t ln_len(const uint8_t *cage, uint32_t o) {
    if (TAG(o) == STAG_STRING || (TAG(o) == 0 && (uint8_t)LH(o) == CELL_ARRAY)) {
        uint32_t n = (uint32_t)(LH(o & ~7u) >> 32);
        if (LIKELY(n < (1u << 28))) return (n << 3) | STAG_SMI;
    }
    return SV_EMPTY;
}
LN_NI uint32_t ln_len_slow(VmState *vm, LRoot *top, uint32_t o) {
    ENTER();
    uint64_t r;
    if (ibex_aot_get_length(vm, vm->cage_base, UNP(o), &r)) return ln_pack(vm, r);
    uint64_t getter = 0;
    r = ibex_slow_get_length_dispatch(vm, UNP(o), &getter);
    if (getter != 0 && vm->status == DISPATCH_OK) return ln_call_wide(vm, getter, r, NULL, 0);
    return ln_ret(vm, r);
}

/* Allocation: 0 means the nursery is full. */
LN_IN uint32_t ln_bump(VmState *vm, uint32_t size) {
    uint32_t p = vm->nursery_ptr;
    if (LN_STRESS && vm->gc_stress) return 0;
    if (UNLIKELY(p + size > vm->nursery_end)) return 0;
    vm->nursery_ptr = p + size;
    return p;
}

/* Arithmetic. */
#define SMI2(a, b) (((((a) ^ STAG_SMI) | ((b) ^ STAG_SMI)) & 7u) == 0)
#define SMI(i) (((uint32_t)(i) << 3) | STAG_SMI)
/* A short one-byte piece after another one, or at the end of the string that grows in its own buffer. */
LN_IN uint32_t ln_concat(VmState *vm, uint32_t a, uint32_t b) {
    uint8_t *cage = vm->cage_base;
    a -= STAG_STRING; b -= STAG_STRING;
    uint32_t ma = (uint32_t)LH(a), n = (uint32_t)(LH(b) >> 32), m = (uint32_t)(LH(a) >> 32), p;
    if ((LH(b) & (0xffu | FLAG_TWO_BYTE)) != CELL_STRING_INLINE || n == 0) return SV_EMPTY;
    if ((ma & (0xffu | FLAG_TWO_BYTE)) == CELL_STRING_INLINE) {
        if (m == 0 || n + m > 256u || (p = ln_bump(vm, (OFF_STR_INLINE_DATA + n + m + 7u) & ~7u)) == 0) return SV_EMPTY;
        LH(p) = CELL_STRING_INLINE | ((uint64_t)(n + m) << 32); LW(p + 8u) = (uint64_t)(n + m) << 32;
        ibex_append_bytes(cage + p + OFF_STR_INLINE_DATA, cage + a + OFF_STR_INLINE_DATA, m);
        ibex_append_bytes(cage + p + OFF_STR_INLINE_DATA + m, cage + b + OFF_STR_INLINE_DATA, n);
        return p | STAG_STRING;
    }
    uint32_t used = vm->str_append_used;
    if ((ma & (0xffu | FLAG_EXTERNAL | FLAG_COW | FLAG_HOST_ARENA | FLAG_TWO_BYTE)) != (CELL_STRING_EXT | FLAG_EXTERNAL) || vm->str_append_base == NULL
        || LF(a + OFF_STR_EXT_EXT_ID) != vm->str_append_ext_id || LF(a + OFF_STR_EXT_EPT) != vm->str_append_ept_handle || LF(a + OFF_STR_EXT_BYTE_LEN) != used
        || m != used || used > vm->str_append_cap || n > vm->str_append_cap - used || used + n > 0x3fffffffu || (p = ln_bump(vm, 32u)) == 0) return SV_EMPTY;
    ibex_append_bytes(vm->str_append_base + used, cage + b + OFF_STR_INLINE_DATA, n);
    vm->str_append_used = used += n;
    LH(p) = CELL_STRING_EXT | FLAG_EXTERNAL | ((uint64_t)used << 32);
    LW(p + 8u) = (uint64_t)vm->str_append_ext_id << 32; LW(p + 16u) = vm->str_append_ept_handle; LW(p + 24u) = used;
    return p | STAG_STRING;
}
LN_NI uint32_t ln_add_any(VmState *vm, LRoot *top, uint32_t a, uint32_t b) {
    ENTER();
    uint64_t x = UNP(a), y = UNP(b), r;
    if (x < FIRST_TAG_BITS && y < FIRST_TAG_BITS) return ln_pack(vm, f64_to_u64(u64_to_f64(x) + u64_to_f64(y)));
    if (ibex_aot_try_add(vm, vm->cage_base, x, y, &r)) return ln_pack(vm, r);
    return ln_ret(vm, ibex_slow_add(vm, x, y));
}
/* The operands as doubles, unless one is no number. */
LN_IN int ln_f64(const uint8_t *cage, uint32_t v, double *out) {
    if (TAG(v) == STAG_SMI) { *out = (double)((int32_t)v >> 3); return 1; }
    if (TAG(v) != STAG_BOXED_DOUBLE) return 0;
    *out = u64_to_f64(LW(v - STAG_BOXED_DOUBLE + 8u)); return 1;
}
LN_NI uint32_t ln_box(VmState *vm, LRoot *top, double r) { ENTER(); return ln_pack(vm, f64_to_u64(r)); }
LN_IN uint32_t ln_num(VmState *vm, LRoot *top, double r) {
    int32_t i = r > -268435457.0 && r < 268435456.0 ? (int32_t)r : INT32_MIN;
    uint32_t v;
    if (i != INT32_MIN && f64_to_u64((double)i) == f64_to_u64(r)) return SMI(i);
    if (LIKELY(r == r) && try_box_f64_fast(vm, vm->cage_base, f64_to_u64(r), &v)) return v;
    return ln_box(vm, top, r);
}
LN_NI uint32_t ln_add_slow(VmState *vm, LRoot *top, uint32_t a, uint32_t b) {
    uint32_t v = TAG(a) == STAG_STRING && TAG(b) == STAG_STRING ? ln_concat(vm, a, b) : SV_EMPTY;
    const uint8_t *cage = vm->cage_base;
    double p, q;
    if (LIKELY(v != SV_EMPTY)) return v;
    if (ln_f64(cage, a, &p) && ln_f64(cage, b, &q)) return ln_num(vm, top, p + q);
    return ln_add_any(vm, top, a, b);
}
LN_NI uint32_t ln_binop_slow(VmState *vm, LRoot *top, uint32_t op, uint32_t a, uint32_t b) {
    ENTER();
    uint64_t x = UNP(a), y = UNP(b);
    double p, q, r;
    if (!inline_prim_to_f64(x, &p) || !inline_prim_to_f64(y, &q)) return ln_ret(vm, ibex_slow_num_binop(vm, op, x, y));
    switch (op) {
    case 0: r = p + q; break;
    case 1: r = p - q; break;
    case 2: r = p * q; break;
    case 3: r = p / q; break;
    case 4: r = aot_fmod(p, q); break;
    case 5: r = (double)(js_to_i32(p) & js_to_i32(q)); break;
    case 6: r = (double)(js_to_i32(p) | js_to_i32(q)); break;
    case 7: r = (double)(js_to_i32(p) ^ js_to_i32(q)); break;
    case 8: r = (double)(int32_t)((uint32_t)js_to_i32(p) << ((uint32_t)js_to_i32(q) & 31u)); break;
    case 9: r = (double)(js_to_i32(p) >> ((uint32_t)js_to_i32(q) & 31u)); break;
    default: r = (double)((uint32_t)js_to_i32(p) >> ((uint32_t)js_to_i32(q) & 31u)); break;
    }
    return ln_pack(vm, f64_to_u64(r));
}
LN_NI uint32_t ln_binop(VmState *vm, LRoot *top, uint32_t op, uint32_t a, uint32_t b) {
    const uint8_t *cage = vm->cage_base;
    double p, q;
    if (LIKELY(op < 4u && ln_f64(cage, a, &p) && ln_f64(cage, b, &q))) return ln_num(vm, top, op == 0 ? p + q : op == 1 ? p - q : op == 2 ? p * q : p / q);
    return ln_binop_slow(vm, top, op, a, b);
}
LN_NI uint32_t ln_unop(VmState *vm, LRoot *top, uint32_t op, uint32_t a) {
    ENTER();
    uint64_t x = UNP(a);
    if (x < FIRST_TAG_BITS) return ln_pack(vm, f64_to_u64(op == 0 ? -u64_to_f64(x) : (double)~js_to_i32(u64_to_f64(x))));
    return ln_ret(vm, ibex_slow_num_unop(vm, op, x));
}
LN_NI uint32_t ln_incdec(VmState *vm, LRoot *top, uint32_t a, int32_t delta) {
    ENTER();
    double d;
    if (inline_prim_to_f64(UNP(a), &d)) return ln_pack(vm, f64_to_u64(delta == 0 ? d : d + (double)delta)); /* `x++` keeps -0 */
    return ln_ret(vm, ibex_slow_inc_dec(vm, UNP(a), delta));
}
/* Results of the fast forms: SV_EMPTY means "take the slow call". */
LN_IN uint32_t ln_add(uint32_t a, uint32_t b) {
    int32_t r;
    if (LIKELY(SMI2(a, b)) && !__builtin_add_overflow((int32_t)a, (int32_t)(b - STAG_SMI), &r)) return (uint32_t)r;
    return SV_EMPTY;
}
LN_IN uint32_t ln_sub(uint32_t a, uint32_t b) {
    int32_t r;
    if (LIKELY(SMI2(a, b)) && !__builtin_sub_overflow((int32_t)a, (int32_t)(b - STAG_SMI), &r)) return (uint32_t)r;
    return SV_EMPTY;
}
LN_IN uint32_t ln_mul(uint32_t a, uint32_t b) {
    int32_t r;
    if (LIKELY(SMI2(a, b)) && !__builtin_mul_overflow((int32_t)a >> 3, (int32_t)(b - STAG_SMI), &r)
        && (r != 0 || (int32_t)(a | b) >= 0)) return (uint32_t)r | STAG_SMI;
    return SV_EMPTY;
}
LN_IN uint32_t ln_and(uint32_t a, uint32_t b) { return LIKELY(SMI2(a, b)) ? a & b : SV_EMPTY; }
LN_IN uint32_t ln_or(uint32_t a, uint32_t b) { return LIKELY(SMI2(a, b)) ? a | b : SV_EMPTY; }
LN_IN uint32_t ln_xor(uint32_t a, uint32_t b) { return LIKELY(SMI2(a, b)) ? (a ^ b) | STAG_SMI : SV_EMPTY; }
LN_IN uint32_t ln_shl(uint32_t a, uint32_t b) {
    if (!LIKELY(SMI2(a, b))) return SV_EMPTY;
    int32_t r = (int32_t)((uint32_t)((int32_t)a >> 3) << ((b >> 3) & 31u));
    return (uint32_t)r + (1u << 28) < (1u << 29) ? SMI(r) : SV_EMPTY;
}
LN_IN uint32_t ln_shr(uint32_t a, uint32_t b) { return LIKELY(SMI2(a, b)) ? SMI(((int32_t)a >> 3) >> ((b >> 3) & 31u)) : SV_EMPTY; }
/* The operands as 32-bit integers, for numbers outside the SmallInt range. */
LN_IN int ln_i32(const uint8_t *cage, uint32_t v, int32_t *out) {
    if (TAG(v) == STAG_SMI) { *out = (int32_t)v >> 3; return 1; }
    if (TAG(v) != STAG_BOXED_DOUBLE) return 0;
    *out = js_to_i32(u64_to_f64(LW((v & ~7u) + 8u))); return 1;
}
/* SV_EMPTY when the number needs a box and the nursery is full. */
LN_IN uint32_t ln_int(VmState *vm, int32_t r) {
    if (LIKELY((uint32_t)r + (1u << 28) < (1u << 29))) return SMI(r);
    uint32_t v;
    return try_box_f64_fast(vm, vm->cage_base, f64_to_u64((double)r), &v) ? v : SV_EMPTY;
}
LN_NI uint32_t ln_bits(VmState *vm, LRoot *top, uint32_t op, uint32_t a, uint32_t b) {
    const uint8_t *cage = vm->cage_base;
    int32_t p, q, r;
    if (!ln_i32(cage, a, &p) || !ln_i32(cage, b, &q)) return ln_binop(vm, top, op, a, b);
    r = op == 5 ? p & q : op == 6 ? p | q : p ^ q;
    uint32_t v = ln_int(vm, r);
    if (LIKELY(v != SV_EMPTY)) return v;
    ENTER();
    return ln_pack(vm, f64_to_u64((double)r));
}
LN_IN uint32_t ln_ushr(uint32_t a, uint32_t b) {
    if (!LIKELY(SMI2(a, b))) return SV_EMPTY;
    uint32_t r = (uint32_t)((int32_t)a >> 3) >> ((b >> 3) & 31u);
    return r < (1u << 28) ? SMI(r) : SV_EMPTY;
}

/* Conditions. 2 means an exception where one is possible. */
LN_NI uint32_t ln_truthy_slow(VmState *vm, uint32_t v) { return inline_truthy(vm, vm->cage_base, UNP(v)); }
LN_IN uint32_t ln_truthy(VmState *vm, uint32_t v) {
    uint32_t t = TAG(v);
    if (t == STAG_IMMEDIATE) return v == SV_TRUE;
    if (t == STAG_OBJECT) return 1;
    if (t == STAG_SMI) return v != STAG_SMI;
    if (t == STAG_STRING) { const uint8_t *cage = vm->cage_base; return LH(v & ~7u) >> 32 != 0; }
    return ln_truthy_slow(vm, v);
}
/* Strings of one length. */
LN_NI uint32_t ln_same_text(VmState *vm, uint32_t a, uint32_t b) {
    const uint8_t *cage = vm->cage_base, *p = cage + (a - STAG_STRING), *q = cage + (b - STAG_STRING);
    uint32_t n = (uint32_t)(LH(a - STAG_STRING) >> 32), i = 0;
    if (((LH(a - STAG_STRING) ^ CELL_STRING_INLINE) | (LH(b - STAG_STRING) ^ CELL_STRING_INLINE)) & (0xffu | FLAG_TWO_BYTE)) return inline_str_strict_eq(vm, cage, UNP(a), UNP(b));
    p += OFF_STR_INLINE_DATA; q += OFF_STR_INLINE_DATA;
    if (n == 0) return 1;
    if (n < 8u) {
        /* Cells are padded to eight bytes. */
        uint64_t x, y;
        memcpy(&x, p, 8); memcpy(&y, q, 8);
        return (x ^ y) << (64u - n * 8u) == 0;
    }
    for (;;) {
        uint64_t x, y;
        memcpy(&x, p + i, 8); memcpy(&y, q + i, 8);
        if (x != y) return 0;
        if (i + 8u >= n) return 1;
        i = i + 16u > n ? n - 8u : i + 8u;
    }
}
LN_NI uint32_t ln_seq_slow(VmState *vm, uint32_t a, uint32_t b) {
    uint64_t x = UNP(a), y = UNP(b);
    if (x < FIRST_TAG_BITS || y < FIRST_TAG_BITS) return u64_to_f64(x) == u64_to_f64(y);
    if ((x & PTAG_MASK) == PTAG_STRING && (y & PTAG_MASK) == PTAG_STRING) return inline_str_strict_eq(vm, vm->cage_base, x, y);
    if ((x & PTAG_MASK) == PTAG_BIGINT && (y & PTAG_MASK) == PTAG_BIGINT) return ibex_slow_strict_eq(vm, x, y);
    return 0;
}
LN_IN uint32_t ln_seq(VmState *vm, uint32_t a, uint32_t b) {
    uint32_t p = TAG(a) - 1u, q = TAG(b) - 1u;
    if (a == b) return LIKELY(p != 2u) ? 1 : ln_seq_slow(vm, a, b);
    if (p == 0 && q == 0) {
        const uint8_t *cage = vm->cage_base;
        return LH(a - 1u) >> 32 == LH(b - 1u) >> 32 && ln_same_text(vm, a, b);
    }
    if (p < 4u && q < 4u && !(p == 3u && q == 3u)) return ln_seq_slow(vm, a, b);
    return 0;
}
/* `a` against a literal of `n` one-byte units, where 1 <= n <= 8. */
LN_IN uint32_t ln_literal(VmState *vm, uint32_t a, uint32_t b, uint32_t n, uint64_t text) {
    const uint8_t *cage = vm->cage_base;
    if (a == b) return 1;
    if (TAG(a) != STAG_STRING || (uint32_t)(LH(a - STAG_STRING) >> 32) != n) return 0;
    if (UNLIKELY((LH(a - STAG_STRING) & (0xffu | FLAG_TWO_BYTE)) != CELL_STRING_INLINE)) return ln_same_text(vm, a, b);
    return LW(a - STAG_STRING + OFF_STR_INLINE_DATA) << (64u - n * 8u) == text;
}
LN_IN uint32_t ln_nullish(uint32_t v) { return v == SV_UNDEFINED || v == SV_NULL; }
LN_NI uint32_t ln_eq_slow(VmState *vm, LRoot *top, uint32_t a, uint32_t b) {
    if (TAG(a) == TAG(b)) return ln_seq_slow(vm, a, b);
    ENTER();
    uint32_t r = ibex_slow_abstract_eq(vm, UNP(a), UNP(b));
    return vm->status == DISPATCH_OK ? r : 2u;
}
/* 3 means "take the slow call". */
LN_IN uint32_t ln_eq(uint32_t a, uint32_t b) {
    if (ln_nullish(a) | ln_nullish(b)) return ln_nullish(a) & ln_nullish(b);
    if (a == b && TAG(a) != STAG_BOXED_DOUBLE) return 1;
    if (TAG(a) == TAG(b) && (TAG(a) == 0 || TAG(a) == STAG_SMI)) return 0;
    return 3;
}
LN_NI uint32_t ln_cmp_slow(VmState *vm, LRoot *top, uint32_t op, uint32_t a, uint32_t b) {
    const uint8_t *cage = vm->cage_base;
    double p, q;
    if (LIKELY(ln_f64(cage, a, &p) && ln_f64(cage, b, &q))) return op == 0 ? p < q : op == 1 ? p <= q : op == 2 ? p > q : p >= q;
    if (TAG(a) == STAG_STRING && TAG(b) == STAG_STRING && ((LH(a - STAG_STRING) ^ CELL_STRING_INLINE) & (0xffu | FLAG_TWO_BYTE)) == 0 && ((LH(b - STAG_STRING) ^ CELL_STRING_INLINE) & (0xffu | FLAG_TWO_BYTE)) == 0) {
        uint32_t m = (uint32_t)(LH(a - STAG_STRING) >> 32), n = (uint32_t)(LH(b - STAG_STRING) >> 32);
        int32_t c = memcmp(cage + (a - STAG_STRING) + OFF_STR_INLINE_DATA, cage + (b - STAG_STRING) + OFF_STR_INLINE_DATA, m < n ? m : n);
        if (c == 0) c = m < n ? -1 : m > n;
        return op == 0 ? c < 0 : op == 1 ? c <= 0 : op == 2 ? c > 0 : c >= 0;
    }
    uint64_t x = UNP(a), y = UNP(b);
    ENTER();
    uint32_t r = (op == 0 ? ibex_slow_lt : op == 1 ? ibex_slow_le : op == 2 ? ibex_slow_gt : ibex_slow_ge)(vm, x, y);
    return vm->status == DISPATCH_OK ? r : 2u;
}
LN_IN uint32_t ln_cmp(uint32_t op, uint32_t a, uint32_t b) {
    int32_t p = (int32_t)a, q = (int32_t)b;
    if (LIKELY(SMI2(a, b))) return op == 0 ? p < q : op == 1 ? p <= q : op == 2 ? p > q : p >= q;
    return 3;
}
/* `++a < b` */
LN_NI uint32_t ln_incjl(VmState *vm, LRoot *top, uint32_t a, uint32_t b, uint32_t *out) {
    top[0].v = b; top[1].v = 0;
    uint32_t x = ln_incdec(vm, top + 1, a, 1);
    if (x == SV_EMPTY) return 2;
    top[1].v = x;
    uint32_t y = ln_incdec(vm, top + 2, top[0].v, 0);
    if (y == SV_EMPTY) return 2;
    uint32_t r = ln_cmp_slow(vm, top + 2, 0, top[1].v, y);
    *out = top[1].v;
    return r;
}
LN_NI uint32_t ln_typeof_slow(VmState *vm, uint32_t v, uint32_t t) { return inline_typeof_matches(vm, vm->cage_base, UNP(v), t); }
LN_IN uint32_t ln_isfn(VmState *vm, const uint8_t *cage, uint32_t v) {
    uint8_t k = (uint8_t)LH(v);
    if (k == CELL_CLOSURE) return 1;
    if (k == CELL_OBJECT || k == CELL_ARRAY) return v == vm->function_proto;
    return ln_typeof_slow(vm, v, 7u);
}
/* Like `inline_typeof_matches`. */
LN_IN uint32_t ln_typeof(VmState *vm, const uint8_t *cage, uint32_t v, uint32_t t) {
    uint32_t r;
    if (UNLIKELY(TAG(v) == STAG_SYM_OR_CAP)) return ln_typeof_slow(vm, v, t);
    switch (t & 0x7fu) {
    case 0: r = v == SV_UNDEFINED; break;
    case 1: r = v == SV_NULL || (TAG(v) == 0 && !ln_isfn(vm, cage, v)); break;
    case 2: r = v == SV_TRUE || v == SV_FALSE; break;
    case 3: r = TAG(v) == STAG_SMI || TAG(v) == STAG_BOXED_DOUBLE; break;
    case 4: r = TAG(v) == STAG_STRING; break;
    case 7: r = TAG(v) == 0 && ln_isfn(vm, cage, v); break;
    case 8: r = TAG(v) == 0; break;
    default: return ln_typeof_slow(vm, v, t);
    }
    return r ^ (t >> 7);
}
LN_NI __attribute__((pure)) uint32_t ln_typeof_val(VmState *vm, uint32_t v) { return ln_pack(vm, inline_typeof_val(vm, vm->cage_base, UNP(v))); }
#define SVB(x) ((x) ? SV_TRUE : SV_FALSE)

LN_IN uint32_t ln_new_cell(VmState *vm, uint8_t *cage, uint32_t v) {
    uint32_t p = ln_bump(vm, 16u);
    if (UNLIKELY(p == 0)) return SV_EMPTY;
    LH(p) = CELL_UPVAL_CELL; LW(p + 8u) = v;
    return p | STAG_CELL;
}
LN_COLD uint32_t ln_new_cell_slow(VmState *vm, LRoot *top, uint32_t v) { ENTER(); return ln_ret(vm, ibex_slow_new_cell(vm, UNP(v))); }
LN_IN uint32_t ln_new_closure(VmState *vm, uint8_t *cage, uint32_t fn, uint32_t n, uint32_t v) {
    uint32_t p = ln_bump(vm, (24u + n * 4u + 7u) & ~7u);
    if (UNLIKELY(p == 0)) return SV_EMPTY;
    LH(p) = (uint64_t)(CELL_CLOSURE | (n << 16)) | ((uint64_t)fn << 32);
    LW(p + 8u) = vm->function_proto;
    LW(p + 16u) = (uint64_t)vm->cur_module_id << 32;
    for (uint32_t i = 0; i < n; i++) LF(p + 24u + i * 4u) = v;
    return p;
}
LN_COLD uint32_t ln_new_closure_slow(VmState *vm, LRoot *top, uint32_t fn, uint32_t n, uint32_t v) {
    ENTER();
    return ln_ret(vm, n == 1u ? ibex_slow_new_closure1(vm, fn, UNP(v)) : ibex_slow_new_closure(vm, fn, n));
}
LN_IN uint32_t ln_new_object(VmState *vm, uint8_t *cage, uint32_t cap) {
    uint32_t p = ln_bump(vm, (16u + cap * 4u + 7u) & ~7u);
    if (UNLIKELY(p == 0)) return SV_EMPTY;
    LH(p) = (uint64_t)(CELL_OBJECT | (cap << 16)) | ((uint64_t)vm->empty_shape_id << 32);
    LW(p + 8u) = (uint64_t)vm->object_proto << 32;
    for (uint32_t i = 0; i < cap; i++) LF(p + 16u + i * 4u) = SV_EMPTY;
    return p;
}
LN_COLD uint32_t ln_new_object_slow(VmState *vm, LRoot *top, uint32_t cap) { ENTER(); return ln_ret(vm, ibex_slow_new_object(vm, cap)); }
LN_IN uint32_t ln_new_literal(VmState *vm, uint8_t *cage, uint32_t tid) {
    const ObjTmplEntry *t = &vm->obj_tmpls[tid];
    if (UNLIKELY(!t->ready)) return SV_EMPTY;
    uint32_t p = ln_bump(vm, t->alloc_bytes);
    if (UNLIKELY(p == 0)) return SV_EMPTY;
    uint32_t cap = t->inline_cap;
    LH(p) = (uint64_t)(CELL_OBJECT | (cap << 16)) | ((uint64_t)t->shape_id << 32);
    LW(p + 8u) = (uint64_t)vm->object_proto << 32;
    const uint32_t *src = t->slots;
#ifdef __clang__
#pragma clang loop vectorize(disable) unroll(disable)
#endif
    for (uint32_t i = 0; i < cap; i++) LF(p + 16u + i * 4u) = src[i];
    return p;
}
LN_COLD uint32_t ln_new_literal_slow(VmState *vm, LRoot *top, uint32_t tid) { ENTER(); return ln_ret(vm, ibex_slow_new_object_buf(vm, tid)); }
LN_NI uint32_t ln_new_array(VmState *vm, LRoot *top, uint32_t cap) {
    ENTER();
    uint64_t r;
    if (cap <= 64u && ibex_aot_try_new_array(vm, vm->cage_base, cap, &r)) return (uint32_t)r;
    return ln_ret(vm, ibex_slow_new_array(vm, cap));
}
LN_NI uint32_t ln_new_array_buf(VmState *vm, LRoot *top, uint32_t tid) {
    ENTER();
    uint64_t r;
    if (ibex_aot_try_new_array_buf(vm, vm->cage_base, tid, &r)) return (uint32_t)r;
    return ln_ret(vm, ibex_slow_new_array_buf(vm, tid));
}
LN_COLD uint32_t ln_str(VmState *vm, LRoot *top, uint32_t sid) { ENTER(); return ln_ret(vm, ibex_slow_load_str(vm, sid)); }
/* Numbers outside the SmallInt range live in the first root slots. */
LN_COLD uint32_t ln_const(VmState *vm, LRoot *top, uint32_t slot, uint64_t bits) {
    ENTER();
    uint32_t v = ln_pack(vm, bits);
    if (v != SV_EMPTY) vm->lean_base[slot] = v;
    return v;
}

/* Calls. `ln_call_slow` reaches everything outside this unit through the frame of the outermost entry. */
#define LN_MAX_ARGS 16u
LN_NI uint32_t ln_call_slow(VmState *vm, LRoot *top, uint32_t cv, uint32_t tv, const uint32_t *args, uint32_t argc) {
    ENTER();
    uint64_t wide[LN_MAX_ARGS];
    for (uint32_t i = 0; i < argc; i++) wide[i] = UNP(args[i]);
    return ln_call_wide(vm, UNP(cv), UNP(tv), wide, argc);
}
LN_IN uint32_t ln_arg(const uint32_t *args, uint32_t argc, uint32_t i) { return i < argc ? args[i] : SV_UNDEFINED; }
LN_NI uint32_t ln_native_wide(VmState *vm, LRoot *top, uint32_t cv, uint32_t tv, const uint32_t *args, uint32_t argc);
/* Whether a cached entry is an own property: SV_EMPTY when it does not tell. */
LN_IN uint32_t ln_own(VmState *vm, uint32_t o, uint32_t k) {
    const ByValEntry *e = ln_named(vm, o, k);
    uint32_t kind = e != NULL ? e->slot_kind >> 24 : 0;
    if (e == NULL) return SV_EMPTY;
    if (kind == PIC_OWN_INLINE || kind == PIC_OWN_GETTER) return SV_TRUE;
    return (kind == PIC_ABSENT && e->new_shape_id == 0) || kind == PIC_PROTO_INLINE || kind == PIC_PROTO_OVERFLOW || kind == PIC_PROTO_GETTER ? SV_FALSE : SV_EMPTY;
}
/* Builtins that need neither a frame nor wide values. SV_EMPTY means that nothing has happened. */
LN_IN uint32_t ln_simple(VmState *vm, uint32_t bid, uint32_t tv, uint32_t a0, uint32_t a1, uint32_t argc) {
    uint8_t *cage = vm->cage_base;
    switch (bid) {
    case BID_FUNCTION_CALL:
        if (argc != 2u || TAG(tv) != 0 || (LH(tv) & UINT64_C(0xffffffff000000ff)) != (CELL_NATIVE_FN | ((uint64_t)BID_OBJECT_PROTO_HAS_OWN << 32))) return SV_EMPTY;
        return ln_own(vm, a0, a1);
    case BID_OBJECT_PROTO_HAS_OWN: return argc != 0 ? ln_own(vm, tv, a0) : SV_EMPTY;
    case BID_OBJECT_IS: {
        uint32_t a = TAG(a0), b = TAG(a1);
        if (argc < 2u) return SV_EMPTY;
        if (a0 == a1) return SV_TRUE;
        if (((0x18u >> a) & (0x18u >> b) & 1u) != 0) return a == STAG_SMI && b == STAG_SMI ? SV_FALSE : SV_EMPTY;
        return a != b || (a != STAG_STRING && a != STAG_BIGINT) ? SV_FALSE : SV_EMPTY;
    }
    case BID_STRING_CHAR_CODE_AT: {
        const uint8_t *data;
        uint32_t i = a0 >> 3, units, bytes;
        if (argc == 0 || (a0 & 0x80000007u) != STAG_SMI || TAG(tv) != STAG_STRING
            || !str_raw_view(vm, cage, cage + (tv & ~7u), (uint32_t)LH(tv & ~7u), &data, &units, &bytes) || i >= units) return SV_EMPTY;
        return SMI(LH(tv & ~7u) & FLAG_TWO_BYTE ? rd_u16(data + i * 2u) : data[i]);
    }
    case BID_MATH_IMUL: {
        int32_t p, q;
        if (argc < 2u || !ln_i32(cage, a0, &p) || !ln_i32(cage, a1, &q)) return SV_EMPTY;
        return ln_int(vm, (int32_t)((uint32_t)p * (uint32_t)q));
    }
    case BID_MATH_CLZ32: { int32_t p; return argc != 0 && ln_i32(cage, a0, &p) ? SMI(p == 0 ? 32 : __builtin_clz((uint32_t)p)) : SV_EMPTY; }
    case BID_MATH_FLOOR: case BID_MATH_CEIL: case BID_MATH_ROUND: case BID_MATH_TRUNC: {
        double d;
        if (argc == 0 || !ln_f64(cage, a0, &d) || !(d >= 0.0 && d < 268435454.0) || f64_to_u64(d) >> 63) return SV_EMPTY;
        int32_t i = (int32_t)d;
        return SMI(bid == BID_MATH_CEIL ? i + (d > i) : bid == BID_MATH_ROUND ? i + (d - i >= 0.5) : i);
    }
    case BID_MATH_MAX: return argc == 2u && SMI2(a0, a1) ? ((int32_t)a0 > (int32_t)a1 ? a0 : a1) : SV_EMPTY;
    case BID_MATH_MIN: return argc == 2u && SMI2(a0, a1) ? ((int32_t)a0 < (int32_t)a1 ? a0 : a1) : SV_EMPTY;
    case BID_ARRAY_PUSH: return argc == 1u && TAG(tv) == 0 && ln_clean(vm, tv) && ln_append(vm, tv, a0) ? ln_len(cage, tv) : SV_EMPTY;
    case BID_ARRAY_IS_ARRAY: return argc != 0 && (TAG(a0) != 0 || (uint8_t)LH(a0) == CELL_ARRAY || (uint8_t)LH(a0) == CELL_OBJECT) ? SVB(TAG(a0) == 0 && ((uint8_t)LH(a0) == CELL_ARRAY || a0 == vm->array_proto)) : SV_EMPTY;
    default: return SV_EMPTY;
    }
}
/* Call closure `cv` with the elements of a packed array. 0 leaves the call to the runtime, which charges one more tick. */
LN_IN int ln_spread(VmState *vm, LRoot *top, uint32_t cv, uint32_t tv, uint32_t list, uint32_t *out) {
    const uint8_t *cage = vm->cage_base;
    if (TAG(cv) != 0 || (uint8_t)LH(cv) != CELL_CLOSURE || TAG(list) != 0) return 0;
    uint64_t h = LH(list);
    uint32_t st = LF(list + OFF_ARR_STORAGE), kind = (uint32_t)h >> 16, n = (uint32_t)(h >> 32);
    if ((uint8_t)h != CELL_ARRAY || LF(list + OFF_ARR_PROPS) != 0 || n > LN_MAX_ARGS) return 0;
    if (n != 0 && (kind > 2u || st == 0 || n > LF(st + OFF_SVA_LEN))) return 0;
    if (n != 0 && kind == 0) {
        LRoot *held = top + n;
        held[0].v = cv; held[1].v = tv; held[2].v = list;
        for (uint32_t i = 0; i < n; i++) top[i].v = SV_UNDEFINED;
        for (uint32_t i = 0; i < n; i++) {
            /* Making the number can collect, which moves all of these. */
            uint32_t v = ln_box(vm, held + 3, u64_to_f64(LW(LF(held[2].v + OFF_ARR_STORAGE) + OFF_SVA_SLOTS + i * 8u)));
            if (UNLIKELY(v == SV_EMPTY)) { *out = v; return 1; }
            top[i].v = v;
        }
        cv = held[0].v; tv = held[1].v;
    } else {
        for (uint32_t i = 0; i < n; i++) if ((top[i].v = LF(st + OFF_SVA_SLOTS + i * 4u)) == SV_EMPTY) return 0;
    }
    *out = ln_calln(vm, top + n, cv, tv, &top->v, n);
    return 1;
}
/* Natives called through a function value. */
LN_NI uint32_t ln_native(VmState *vm, LRoot *top, uint32_t cv, uint32_t tv, const uint32_t *args, uint32_t argc) {
    uint8_t *cage = vm->cage_base;
    uint32_t bid = (uint32_t)(LH(cv) >> 32);
    switch (bid) {
    case BID_BOUND_CALLBACK: {
        uint32_t id = LF(cv + OFF_NF_BOUND_CAP), self, t, a[LN_MAX_ARGS];
        const BoundFnFast *b = id < vm->num_bound_fn_fast ? &vm->bound_fn_fast[id] : NULL;
        if (b == NULL || b->tag == 0 || b->tag > 3u || argc + b->tag > LN_MAX_ARGS) break;
        if (!pack_sv_noalloc(b->this_arg, &self) || !pack_sv_noalloc(b->target, &t)
            || (b->tag > 1u && !pack_sv_noalloc(b->arg0, &a[0])) || (b->tag > 2u && !pack_sv_noalloc(b->arg1, &a[1]))) break;
        if (TAG(t) != 0 || (uint8_t)LH(t) != CELL_CLOSURE) break;
        for (uint32_t i = 0; i < argc; i++) a[b->tag - 1u + i] = args[i];
        return ln_calln(vm, top, t, self, a, b->tag - 1u + argc);
    }
    case BID_FUNCTION_CALL:
        /* The runtime charges a bound function called this way once. */
        if (TAG(tv) == 0 && (uint8_t)LH(tv) == CELL_NATIVE_FN && LH(tv) >> 32 == BID_BOUND_CALLBACK) break;
        return ln_calln(vm, top, tv, argc ? args[0] : SV_UNDEFINED, args + (argc != 0), argc ? argc - 1u : 0u);
    case BID_FUNCTION_APPLY: {
        uint32_t r;
        if (argc >= 2u && ln_spread(vm, top, tv, args[0], args[1], &r)) return r;
        break;
    }
    case BID_ARRAY_PUSH:
        if (argc == 1u && TAG(tv) == 0 && ln_clean(vm, tv) && ibex_aot_try_array_push(vm, cage, UNP(tv), UNP(args[0]))) return ln_len(cage, tv);
        if (argc > 1u && ln_append_all(vm, tv, args, argc)) return ln_len(cage, tv);
        break;
    case BID_MAP_GET: case BID_MAP_HAS: case BID_SET_HAS: {
        uint64_t k, r;
        if (argc == 0) break;
        ENTER();
        k = UNP(args[0]);
        if (ibex_try_coll_lookup_fast(vm, cage, UNP(tv), &k, (bid << 16) | 1u, &r)) return ln_pack(vm, r);
        break;
    }
    default: break;
    }
    return ln_native_wide(vm, top, cv, tv, args, argc);
}
LN_NI uint32_t ln_native_wide(VmState *vm, LRoot *top, uint32_t cv, uint32_t tv, const uint32_t *args, uint32_t argc) {
    uint8_t *cage = vm->cage_base;
    uint32_t bid = (uint32_t)(LH(cv) >> 32);
    if (argc <= 3u && bid != BID_INVOKE_HOST_CAP && bid != BID_INVOKE_EXTERNAL_NATIVE && bid != BID_FUNCTION_APPLY && bid != BID_REFLECT_APPLY) {
        ENTER();
        uint64_t w[4], r;
        for (uint32_t i = 0; i < argc; i++) w[i] = UNP(args[i]);
        if (ibex_try_call_native_fast(vm, cage, bid, UNP(tv), w, argc, &r)) { vm->record_box_floor = 0; return ln_pack(vm, r); }
    }
    return ln_call_slow(vm, top, cv, tv, args, argc);
}
/* Pass the arguments from the last parameter on as one array. */
LN_NI uint32_t ln_invoke_rest(VmState *vm, LRoot *top, const LEntry *f, uint32_t cv, uint32_t tv, const uint32_t *args, uint32_t argc) {
    uint8_t *cage = vm->cage_base;
    uint32_t at = f->params - 1u, start = f->rest - 1u, n = argc > start ? argc - start : 0, cap = (n < 4u ? 4u : n + 1u) & ~1u;
    uint32_t p = ln_bump(vm, 40u + cap * 4u), arr = p + 16u + cap * 4u, copy[LN_MAX_ARGS], a[4];
    if (LIKELY(p != 0)) {
        LH(p) = CELL_SV_ARRAY | ((uint64_t)cap << 32); LW(p + 8u) = n;
        for (uint32_t i = 0; i < cap; i++) LF(p + 16u + i * 4u) = i < n ? args[start + i] : SV_EMPTY;
        LH(arr) = CELL_ARRAY | (1u << 16) | ((uint64_t)n << 32);
        LW(arr + 8u) = vm->array_proto | ((uint64_t)p << 32);
        LW(arr + 16u) = (uint64_t)vm->empty_shape_id << 32;
    } else {
        LRoot *list = &top[2u + argc];
        top[0].v = cv; top[1].v = tv;
        for (uint32_t i = 0; i < argc; i++) top[2u + i].v = args[i];
        vm->lean_sp = &list->v;
        list->v = (uint32_t)ibex_slow_new_array(vm, cap);
        if (vm->status != DISPATCH_OK) return SV_EMPTY;
        for (uint32_t i = start; i < argc; i++) if (ln_push(vm, list + 1, list->v, top[2u + i].v) == SV_EMPTY) return SV_EMPTY;
        cv = top[0].v; tv = top[1].v; arr = list->v;
        for (uint32_t i = 0; i < argc; i++) copy[i] = top[2u + i].v;
        args = copy;
    }
    for (uint32_t i = 0; i < 4u; i++) a[i] = i == at ? arr : i < at ? ln_arg(args, argc, i) : SV_UNDEFINED;
    for (uint32_t i = 4u; i <= at; i++) top[i - 4u].v = i == at ? arr : ln_arg(args, argc, i);
    return f->fn(vm, top, cv, tv, a[0], a[1], a[2], a[3]);
}
LN_IN uint32_t ln_invoke(VmState *vm, LRoot *top, const LEntry *f, uint32_t cv, uint32_t tv, const uint32_t *args, uint32_t argc) {
    uint32_t a[4];
    if (UNLIKELY(f->rest)) return ln_invoke_rest(vm, top, f, cv, tv, args, argc);
    for (uint32_t i = 0; i < 4u; i++) a[i] = ln_arg(args, argc, i);
    for (uint32_t i = 4u; i < f->params; i++) top[i - 4u].v = ln_arg(args, argc, i);
    return f->fn(vm, top, cv, tv, a[0], a[1], a[2], a[3]);
}
LN_NI uint32_t ln_calln(VmState *vm, LRoot *top, uint32_t cv, uint32_t tv, const uint32_t *args, uint32_t argc) {
    const uint8_t *cage = vm->cage_base;
    if (LIKELY(TAG(cv) == 0)) {
        uint64_t h = LH(cv);
        if (LIKELY((uint8_t)h == CELL_CLOSURE) && LIKELY(LF(cv + OFF_CL_MOD_ID) == vm->cur_module_id)) {
            const LEntry *f = &ln_tab[h >> 32];
            if (LIKELY(f->fn != NULL && !(f->flags & FUNC_FLAG_CLASS_CTOR))) return ln_invoke(vm, top, f, cv, tv, args, argc);
        }
        if ((uint8_t)h == CELL_NATIVE_FN) {
            uint32_t v = ln_simple(vm, (uint32_t)(h >> 32), tv, ln_arg(args, argc, 0), ln_arg(args, argc, 1), argc);
            return v != SV_EMPTY ? v : ln_native(vm, top, cv, tv, args, argc);
        }
    }
    return ln_call_slow(vm, top, cv, tv, args, argc);
}
/* Call with at most three arguments. `ln_call_any` handles what neither a compiled function nor a simple builtin does. */
LN_NI uint32_t ln_call_any(VmState *vm, LRoot *top, uint32_t cv, uint32_t tv, uint32_t a0, uint32_t a1, uint32_t a2, uint32_t argc) {
    top[0].v = a0; top[1].v = a1; top[2].v = a2;
    return ln_calln(vm, top + argc, cv, tv, &top->v, argc);
}
LN_NI uint32_t ln_call(VmState *vm, LRoot *top, uint32_t cv, uint32_t tv, uint32_t a0, uint32_t a1, uint32_t a2, uint32_t argc) {
    const uint8_t *cage = vm->cage_base;
    if (LIKELY(TAG(cv) == 0)) {
        uint64_t h = LH(cv);
        if (LIKELY((uint8_t)h == CELL_CLOSURE) && LIKELY(LF(cv + OFF_CL_MOD_ID) == vm->cur_module_id)) {
            const LEntry *f = &ln_tab[h >> 32];
            if (LIKELY(f->fn != NULL && !(f->flags & FUNC_FLAG_CLASS_CTOR) && f->params <= 4u && !f->rest))
                return f->fn(vm, top, cv, tv, a0, a1, a2, SV_UNDEFINED);
        } else if ((uint8_t)h == CELL_NATIVE_FN) {
            uint32_t v = ln_simple(vm, (uint32_t)(h >> 32), tv, a0, a1, argc);
            if (v != SV_EMPTY) return v;
        }
    }
    return ln_call_any(vm, top, cv, tv, a0, a1, a2, argc);
}
LN_IN int ln_is(VmState *vm, const uint8_t *cage, uint32_t cv, uint32_t fn) {
    return LIKELY(TAG(cv) == 0) && LIKELY((LH(cv) & UINT64_C(0xffffffff000000ff)) == (((uint64_t)fn << 32) | CELL_CLOSURE))
        && LIKELY(LF(cv + OFF_CL_MOD_ID) == vm->cur_module_id);
}
LN_NI uint32_t ln_callprop_slow(VmState *vm, LRoot *top, uint32_t o, uint32_t a0, uint32_t a1, LSite *c, uint32_t argc) {
    LRoot *args = top;
    args[0].v = a0; args[1].v = a1;
    top += argc;
    ENTER();
    Pic4 *pic = ln_pic(vm, c);
    uint64_t key = ln_key(vm, o);
    uint64_t ov = UNP(o), cv;
    if (ibex_aot_compact_get_by_id(vm, vm->cage_base, ov, (uint16_t)c->atom, pic, &cv) != 1) {
        cv = ibex_slow_get_prop_for_call(vm, &ov, c->atom, pic);
        if (UNLIKELY(vm->status != DISPATCH_OK)) return SV_EMPTY;
    }
    ln_share(vm, c->atom, key, pic);
    uint32_t callee, self = SV_EMPTY;
    if (!pack_sv_noalloc(cv, &callee)) callee = SV_UNDEFINED;
    /* The receiver of a numeric method can need a box: root the callee meanwhile. */
    if (!pack_sv_noalloc(ov, &self)) {
        top[0].v = callee; vm->lean_sp = &top[1].v;
        self = ln_pack(vm, ov); callee = top[0].v;
        if (self == SV_EMPTY) return SV_EMPTY;
    }
    return ln_calln(vm, top, callee, self, &args->v, argc);
}
LN_NI uint32_t ln_callprop(VmState *vm, LRoot *top, uint32_t o, uint32_t a0, uint32_t a1, LSite *c, uint32_t argc) {
    uint32_t get = SV_EMPTY, known = ln_shared(vm, o, c, &get);
    if (LIKELY(known != SV_EMPTY)) return ln_call(vm, top, known, o, argc > 0 ? a0 : SV_UNDEFINED, argc > 1u ? a1 : SV_UNDEFINED, SV_UNDEFINED, argc);
    return ln_callprop_slow(vm, top, o, a0, a1, c, argc);
}
LN_NI uint32_t ln_new(VmState *vm, LRoot *top, uint32_t cv, const uint32_t *args, uint32_t argc) {
    uint8_t *cage = vm->cage_base;
    if (LIKELY(TAG(cv) == 0) && LIKELY((uint8_t)LH(cv) == CELL_CLOSURE)) {
        uint32_t id = (uint32_t)(LH(cv) >> 32), shape = LF(cv + OFF_CL_INSTANCE_SHAPE), props = LF(cv + OFF_CL_PROPS);
        uint64_t inst;
        if (LIKELY(shape != 0 && props != 0 && LF(cv + OFF_CL_MOD_ID) == vm->cur_module_id)) {
            const LEntry *f = &ln_tab[id];
            if (LIKELY(f->fn != NULL && !(f->flags & FUNC_FLAG_NON_CONSTRUCTOR_MASK) && vm->funcs[id].code != NULL
                && inline_alloc_ctor_inst(vm, cage, shape, props, vm->funcs[id].ctor_inline_cap, &inst))) {
                top[0].v = (uint32_t)inst;
                uint32_t r = ln_invoke(vm, top + 1, f, cv, (uint32_t)inst, args, argc);
                return r == SV_EMPTY || TAG(r) == 0 ? r : top[0].v;
            }
        }
    }
    ENTER();
    uint64_t wide[LN_MAX_ARGS], ret = ETAG_UNDEFINED;
    for (uint32_t i = 0; i < argc; i++) wide[i] = UNP(args[i]);
    CallFrame *fp = vm->fp;
    int32_t st = ibex_aot_compact_construct(vm, fp, UNP(cv), wide, (uint64_t)argc << 48, &ret);
    vm->fp = fp; vm->record_box_floor = 0;
    if (UNLIKELY(st != DISPATCH_OK)) { if (vm->status == DISPATCH_OK) vm->status = st; return SV_EMPTY; }
    return ln_pack(vm, ret);
}
LN_NI uint32_t ln_builtin_slow(VmState *vm, LRoot *top, uint32_t bid, const uint32_t *args, uint32_t argc) {
    uint8_t *cage = vm->cage_base;
    ENTER();
    uint64_t w[LN_MAX_ARGS] = { 0 }, r = ETAG_UNDEFINED;
    for (uint32_t i = 0; i < argc; i++) w[i] = UNP(args[i]);
    int hit = 0;
    if (argc <= 4u) {
        for (uint32_t i = argc; i < 4u; i++) w[i] = ETAG_UNDEFINED;
        if (bid == 549u) hit = (w[0] & PTAG_MASK) != PTAG_OBJECT ? (r = w[0], 1) : 0;
        else if (bid == 14u && argc == 1u && (w[0] & PTAG_MASK) == PTAG_OBJECT) { r = w[0]; hit = 1; }
        else if (bid == 408u && (w[0] & PTAG_MASK) != PTAG_OBJECT) { r = ETAG_FALSE; hit = 1; }
        else if (bid == 408u) {
            const uint8_t *a = cage + (uint32_t)w[0];
            if (a[0] != CELL_ARRAY || rd_u32(a + 8) != vm->array_proto || rd_u32(a + 16) != 0
                || (argc >= 2u && w[1] == ETAG_TRUE && (rd_u32(a) >> 16) > 1u)) { r = ETAG_FALSE; hit = 1; }
            else if (vm->fast_array_valid_epoch == vm->proto_epoch) { r = ETAG_TRUE; hit = 1; }
        }
        else if (bid == 409u) hit = ibex_try_call_native_fast(vm, cage, 409u, ETAG_UNDEFINED, w, 1u, &r);
        else if (bid == 402u) hit = ibex_try_private_brand_get(vm, cage, w[0], w[1], &r);
        else if (bid == 407u) hit = ibex_try_object_rest_fast(vm, cage, w, argc, &r);
        else if (bid == 14u || bid == 170u || bid == 250u || bid == 410u || bid == 411u || bid == 568u || bid == 571u || bid == 574u || bid == 575u)
            hit = argc <= 3u && ibex_try_call_builtin_extra(vm, cage, bid, w, argc, &r);
    }
    if (!hit) {
        CallFrame *fp = vm->fp;
        r = ibex_slow_call_builtin(vm, bid, w, argc);
        vm->fp = fp;
    }
    vm->record_box_floor = 0;
    return ln_ret(vm, r);
}
LN_NI uint32_t ln_builtin(VmState *vm, LRoot *top, uint32_t bid, const uint32_t *args, uint32_t argc) {
    uint8_t *cage = vm->cage_base;
    uint32_t r;
    if (bid == BID_REFLECT_APPLY && argc == 3u && ln_spread(vm, top, args[0], args[1], args[2], &r)) return r;
    if (bid == 549u && TAG(args[0]) != 0) return args[0];
    if (bid == 14u && argc == 1u && TAG(args[0]) == 0) return args[0];
    if (bid == 408u) {
        uint32_t a = args[0];
        if (TAG(a) != 0 || (uint8_t)LH(a) != CELL_ARRAY || LF(a + OFF_ARR_PROTO) != vm->array_proto || LF(a + OFF_ARR_PROPS) != 0) return SV_FALSE;
        if (vm->fast_array_valid_epoch == vm->proto_epoch && (argc < 2u || args[1] != SV_TRUE)) return SV_TRUE;
    }
    return ln_builtin_slow(vm, top, bid, args, argc);
}

/* @ref LLP 0004#filtered-property-copies — the copy loop of ordinary code. */
LN_NI int ln_copy(VmState *vm, uint64_t site, uint32_t from, uint32_t to, uint32_t binding, uint32_t atom, uint32_t fn, uint32_t ic, const uint32_t *excluded, uint32_t count) {
    if (UNLIKELY(vm->funcs[fn].code == NULL)) (void)ibex_slow_verify_fn(vm, fn);
    return ibex_aot_filtered_copy(vm, vm->cage_base, site, UNP(from), UNP(to), PTAG_CELL | (binding & ~7u), (uint16_t)atom, &vm->funcs[fn].ics[ic], excluded, count, &vm->fuel_budget_left);
}

LN_NI uint32_t ln_iter_open(VmState *vm, LRoot *top, uint32_t v) {
    ENTER();
    uint64_t r;
    if (!ibex_try_iter_open_fast(vm, vm->cage_base, UNP(v), &r)) r = ibex_slow_iter_open(vm, UNP(v));
    return ln_ret(vm, r);
}
/* 0 has stored a value, 1 is done, 2 is an exception. */
LN_NI uint32_t ln_iter_next(VmState *vm, LRoot *top, uint32_t it, uint32_t next, uint32_t *out) {
    ENTER();
    uint64_t v = ETAG_UNDEFINED;
    int k = ibex_try_iter_next_raw(vm, vm->cage_base, UNP(it), UNP(next), &v);
    uint32_t done = k != 0 ? k == 2 : ibex_slow_iter_next(vm, UNP(it), UNP(next), &v);
    if (vm->status != DISPATCH_OK) return 2;
    return done ? 1u : (*out = ln_pack(vm, v)) == SV_EMPTY ? 2u : 0u;
}
LN_NI uint32_t ln_iter_close(VmState *vm, LRoot *top, uint32_t it, uint32_t flags) {
    ENTER();
    if (!ibex_try_iter_close_fast(vm, vm->cage_base, UNP(it))) ibex_slow_iter_close(vm, UNP(it), flags);
    return ln_ret(vm, ETAG_UNDEFINED);
}
LN_NI uint32_t ln_define(VmState *vm, LRoot *top, uint32_t o, uint32_t k, uint32_t v, uint32_t flags) {
    ENTER();
    if (flags != 0x1cu || !ibex_try_create_data_prop_fast(vm, vm->cage_base, UNP(o), UNP(k), UNP(v)))
        ibex_slow_define_own(vm, UNP(o), UNP(k), UNP(v), flags);
    return ln_ret(vm, ETAG_UNDEFINED);
}
LN_NI uint32_t ln_instanceof(VmState *vm, LRoot *top, uint32_t a, uint32_t b) {
    ENTER();
    uint32_t r;
    if (!ibex_rt_instanceof_fast(vm, vm->cage_base, UNP(a), UNP(b), &r)) r = ibex_slow_instanceof(vm, UNP(a), UNP(b));
    return ln_ret(vm, ETAG_BOOL | r);
}
LN_NI uint32_t ln_in_slow(VmState *vm, LRoot *top, uint32_t k, uint32_t o) {
    ENTER();
    uint64_t r;
    if (ibex_try_in_obj_str_fast(vm, vm->cage_base, UNP(k), UNP(o), &r)) return ln_pack(vm, r);
    if (inline_in_dense_array(vm, vm->cage_base, UNP(k), UNP(o))) return SV_TRUE;
    r = ETAG_BOOL | ibex_slow_in(vm, UNP(k), UNP(o));
    return ln_ret(vm, r);
}
LN_NI uint32_t ln_in(VmState *vm, LRoot *top, uint32_t k, uint32_t o) {
    if (LIKELY(TAG(k) == STAG_SMI) && ln_at(vm->cage_base, o, k) != SV_EMPTY) return SV_TRUE;
    const ByValEntry *e = ln_named(vm, o, k);
    if (e != NULL) {
        uint32_t kind = e->slot_kind >> 24;
        if (kind == PIC_OWN_INLINE || kind == PIC_PROTO_INLINE || kind == PIC_PROTO_OVERFLOW || kind == PIC_OWN_GETTER || kind == PIC_PROTO_GETTER) return SV_TRUE;
        if (kind == PIC_ABSENT && e->new_shape_id == 0) return SV_FALSE;
    }
    return ln_in_slow(vm, top, k, o);
}
LN_NI uint32_t ln_delete(VmState *vm, LRoot *top, uint32_t o, uint32_t k) { ENTER(); uint32_t r = ibex_slow_delete_by_val(vm, UNP(o), UNP(k)); return ln_ret(vm, ETAG_BOOL | r); }
LN_NI uint32_t ln_delete_id(VmState *vm, LRoot *top, uint32_t o, uint32_t atom) { ENTER(); uint32_t r = ibex_slow_delete_by_id(vm, UNP(o), atom); return ln_ret(vm, ETAG_BOOL | r); }
LN_NI uint32_t ln_new_with_proto(VmState *vm, LRoot *top, uint32_t proto, uint32_t cap) { ENTER(); return ln_ret(vm, ibex_slow_new_object_proto(vm, UNP(proto), cap)); }
LN_COLD uint32_t ln_throw(VmState *vm, uint32_t v) { vm->exception = UNP(v); vm->status = DISPATCH_THROW; return SV_EMPTY; }
LN_COLD uint32_t ln_throw_error(VmState *vm, LRoot *top, uint32_t kind, uint32_t msg) {
    ENTER(); ibex_slow_throw_error(vm, kind, msg); if (vm->status == DISPATCH_OK) vm->status = DISPATCH_THROW; return SV_EMPTY;
}
LN_COLD uint32_t ln_require(VmState *vm, LRoot *top) { ENTER(); ibex_slow_require_object(vm); return ln_ret(vm, ETAG_UNDEFINED); }
/* Take the exception over in a handler. */
LN_COLD uint32_t ln_catch(VmState *vm, LRoot *top) {
    ENTER();
    vm->status = DISPATCH_OK;
    return ln_pack(vm, vm->exception);
}

/* The slice of fuel ran out. */
LN_COLD uint32_t ln_refill(VmState *vm, LRoot *top) {
    ENTER();
    vm->fuel_budget_left = ibex_slow_budget(vm);
    return vm->fuel_budget_left == 0 ? SV_EMPTY : SV_UNDEFINED;
}

/* Half of the native stack of this thread stays free for the runtime, which bounds its own nesting by count. */
static _Thread_local uintptr_t ln_stack_low;
LN_COLD uintptr_t ln_stack_bound(void) {
#if defined(__APPLE__)
    size_t size = pthread_get_stacksize_np(pthread_self());
    return (uintptr_t)pthread_get_stackaddr_np(pthread_self()) - size + size / 2u;
#elif defined(__linux__)
    extern int pthread_getattr_np(pthread_t, pthread_attr_t *);
    pthread_attr_t attr; void *low; size_t size;
    if (pthread_getattr_np(pthread_self(), &attr) == 0) {
        int known = pthread_attr_getstack(&attr, &low, &size) == 0;
        pthread_attr_destroy(&attr);
        if (known) return (uintptr_t)low + size / 2u;
    }
#endif
    return (uintptr_t)__builtin_frame_address(0) - (128u << 10);
}
/* The VM that the learned shapes of this unit belong to.
 * shortcut: any other VM, and this one after a realm reset, runs ordinary code; clear the tables if such hosts need the speed. */
extern uint32_t ibex_aot_lean_allowed(VmState *vm);
static uint32_t ln_serial;
LN_NI int ln_claim(VmState *vm) {
    uint32_t serial = ibex_aot_lean_allowed(vm), none = 0;
    return serial != 0 && (__atomic_load_n(&ln_serial, __ATOMIC_RELAXED) == serial
        || __atomic_compare_exchange_n(&ln_serial, &none, serial, 0, __ATOMIC_RELAXED, __ATOMIC_RELAXED));
}
/* Enter this unit from a published frame. */
LN_NI int32_t ln_enter(VmState *vm, CallFrame *fp, uint64_t *out, IbexAotFn old, uint32_t fn, uint32_t consts) {
    if (UNLIKELY(vm->fuel_remaining_u64 != UINT64_MAX || (!LN_STRESS && vm->gc_stress)
        || (vm->lean_owner != NULL && vm->lean_owner != ln_tab))) return old(vm, fp, out);
    int first = vm->lean_owner == NULL || vm->lean_sp == vm->lean_base + consts;
    if (first) {
        if (UNLIKELY(!ln_claim(vm))) return old(vm, fp, out);
        if (vm->lean_owner == NULL) memset(vm->lean_base, 0, consts * 4u);
        vm->lean_owner = ln_tab;
        if (ln_stack_low == 0) ln_stack_low = ln_stack_bound();
        vm->lean_limit = ln_stack_low;
        vm->lean_sp = vm->lean_base + consts;
    }
    uint32_t *sp = vm->lean_sp, *base = sp + 1;
    LRoot *top = (LRoot *)base;
    *out = ETAG_UNDEFINED;
    if (LN_STACK_FULL(top)) return ibex_slow_stack_overflow(vm);
    const LEntry *f = &ln_tab[fn];
    uint32_t n = f->params;
    vm->record_box_floor = 0;
    *sp = LN_MARK((uint32_t)(fp - vm->frames_base), 1u);
    vm->lean_sp = base;
    /* Each pack can collect, so finish them before reading any back. */
    for (uint32_t i = 0; i < n + 2u; i++) {
        uint64_t w = 0;
        if (UNLIKELY(f->rest && i + 1u == n) && !ibex_try_new_rest_array_fast(vm, vm->cage_base, fp, f->rest - 1u, &w)) {
            vm->fp = fp;
            w = ibex_slow_new_rest_array(vm, f->rest - 1u);
            if (vm->status != DISPATCH_OK) { vm->lean_sp = sp; return vm->status; }
        }
        uint32_t v = ln_pack(vm, w != 0 ? w : i < n ? fp->regs[i] : i == n ? fp->closure : fp->this_val);
        if (UNLIKELY(v == SV_EMPTY)) { vm->lean_sp = sp; return vm->status; }
        base[i] = v; vm->lean_sp = base + i + 1u;
    }
    uint32_t a[4], cl = base[n], tv = base[n + 1u];
    for (uint32_t i = 0; i < 4u; i++) a[i] = i < n ? base[i] : SV_UNDEFINED;
    for (uint32_t i = 4u; i < n; i++) base[i - 4u] = base[i];
    vm->fuel_budget_left++;
    uint32_t r = f->fn(vm, top, cl, tv, a[0], a[1], a[2], a[3]);
    vm->lean_sp = sp;
    vm->fp = fp;
    if (UNLIKELY(r == SV_EMPTY)) return vm->status;
    *out = UNP(r);
    return DISPATCH_OK;
}
