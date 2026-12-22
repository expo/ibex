/* @ref LLP 0037.000#139 — share the data and call proofs with the
 * linked Linux runtime. The separate relative proof extends VmState. */
#if defined(__APPLE__) && defined(__aarch64__) && !defined(IBEX_JIT)
#define IBEX_VERIFIED_METHODS
#endif
#if defined(IBEX_VERIFIED_METHODS) || defined(IBEX_AOT_CHECKED_METHODS)
/* @ref LLP 0001#8 — charge the same entry tick as a getter frame.
 * Read only the verified straight-line prefix. Each matched opcode falls through
 * to the next instruction. A hole or an indexed property needs ordinary access. */
IBEX_ALWAYS_INLINE int packed_element(
    uint8_t *cage, uint32_t capture, uint32_t index, uint64_t *value
) {
    if (!capture || (capture & STAG_MASK) != STAG_OBJECT) return 0;
    const uint8_t *arr = cage + (capture & ~7u);
    uint64_t hdr;
    memcpy(&hdr, arr, sizeof(hdr));
    uint32_t meta = (uint32_t)hdr;
    if ((meta & (0xffu | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY
        || (meta >> 16) != 1u || index >= (uint32_t)(hdr >> 32)) return 0;
    uint32_t storage;
    memcpy(&storage, arr + OFF_ARR_STORAGE, sizeof(storage));
    if (storage == 0u) return 0;
    const uint8_t *data = cage + storage;
    uint32_t used;
    memcpy(&used, data + OFF_SVA_LEN, sizeof(used));
    if (index >= used) return 0;
    uint32_t sv;
    memcpy(&sv, data + OFF_SVA_SLOTS + (size_t)index * 4u, sizeof(sv));
    if (sv == SV_EMPTY) return 0;
    *value = unpack_sv(cage, sv);
    return 1;
}

/* @ref LLP 0037.000#12 — match modules_rt/leaf.rs. The store site has its
 * own writable cache. Never use a read hit alone as permission to write. */
enum {
    LEAF_INDEXED = IBEX_INDEXED, LEAF_STORE_CAPTURE = IBEX_STORE_CAPTURE,
    LEAF_READ_ADVANCE = IBEX_READ_ADVANCE, LEAF_MEMO_READ = IBEX_MEMO_READ,
    LEAF_WRITE_ADVANCE = IBEX_WRITE_ADVANCE, LEAF_ARRAY_RETURN = IBEX_ARRAY_RETURN,
    LEAF_REST_APPLY = IBEX_REST_APPLY, LEAF_RELATIVE_INDEX = IBEX_RELATIVE_INDEX,
    LEAF_RELATIVE_GETTER = IBEX_RELATIVE_GETTER
};

IBEX_ALWAYS_INLINE uint8_t *leaf_slot(uint8_t *cage, uint8_t *obj, const Pic4 *pic) {
    const PicEntry *e = pic->entries;
    if (*obj != CELL_OBJECT || rd_u32(obj + OFF_HDR_EXTRA) != e->shape_id) return NULL;
    /* The same shape can have more inline capacity after constructor
     * warmup. The cache encodes a logical slot, not an address. */
    uint32_t slot = e->slot, cap = rd_u32(obj) >> 16;
    if ((uint8_t)e->kind_epoch == PIC_OWN_OVERFLOW) slot += e->aux_u32;
    else if ((uint8_t)e->kind_epoch != PIC_OWN_INLINE) return NULL;
    if (slot < cap) return obj + OFF_OBJ_SLOTS + slot * 4u;
    uint32_t off = rd_u32(obj + OFF_OBJ_OVERFLOW);
    if (!off || slot - cap >= rd_u32(cage + off + OFF_SVA_LEN)) return NULL;
    return cage + off + OFF_SVA_SLOTS + (size_t)(slot - cap) * 4u;
}

/* @ref LLP 0037.000#12 — the positive Array.isArray arm requires
 * a plain array and a live, unbound native method. */
static __attribute__((noinline)) int try_array_return(
    const VmState *vm, uint8_t *cage, const FuncExecMeta *f, uint64_t closure, uint64_t receiver, uint64_t *out
) {
    if ((receiver & PTAG_MASK) != PTAG_OBJECT || cage[(uint32_t)receiver] != CELL_ARRAY) return 0;
    uint64_t owner, method;
    if (!inline_pic_get_own_props(cage, vm->global_obj, f->ics, &owner) ||
        (owner & PTAG_MASK) != PTAG_OBJECT || cage[(uint32_t)owner] != CELL_NATIVE_FN) return 0;
    uint32_t props = rd_u32(cage + (uint32_t)owner + OFF_NF_PROPS);
    if (!props || !inline_pic_get_own_props(cage, props, f->ics + 1, &method) ||
        unbound_native_id(cage, method) != BID_ARRAY_IS_ARRAY) return 0;
    uint32_t capture = rd_u32(cage + (uint32_t)closure + OFF_CL_UPVALS + (uint8_t)f->init_data * 4u);
    return packed_element(cage, capture, f->init_data >> 8, out);
}

/* @ref LLP 0037.000#16 — resolve both forwarded calls from their live
 * closures and caches. Selector and target reuse the same stack window. */
static __attribute__((noinline)) const FuncExecMeta *forwarded_target(
    const VmState *vm, uint8_t *cage, const FuncExecMeta *f, uint64_t closure,
    uint64_t receiver, const uint64_t *child_regs, uint64_t *target
) {
    if (vm->nursery_end < vm->nursery_ptr || vm->nursery_end - vm->nursery_ptr < 48u) return NULL;
    const uint8_t *cl = cage + (uint32_t)closure;
    uint8_t idx = (uint8_t)f->init_data;
    if (*cl != CELL_CLOSURE || (rd_u32(cl) >> 16) <= idx) return NULL;
    uint32_t sv = rd_u32(cl + OFF_CL_UPVALS + idx * 4u);
    if (!sv || (sv & STAG_MASK) != STAG_OBJECT) return NULL;
    uint64_t selector = PTAG_OBJECT | sv, method;
    uint32_t id = forwarded_closure_id(vm, selector);
    if (id == UINT32_MAX) return NULL;
    const FuncExecMeta *select = &vm->funcs[id];
    if (select->init_kind != LEAF_ARRAY_RETURN || (select->aot_fn && !f->aot_fn) || !select->code ||
        vm->reg_stack_end - child_regs < select->num_regs ||
        !inline_pic_get_obj(vm, cage, selector, f->ics, &method) ||
        unbound_native_id(cage, method) != BID_FUNCTION_CALL ||
        !try_array_return(vm, cage, select, selector, receiver, target)) return NULL;
    id = forwarded_closure_id(vm, *target);
    if (id == UINT32_MAX || !vm->funcs[id].code ||
        !inline_pic_get_obj(vm, cage, *target, f->ics + 1, &method) ||
        unbound_native_id(cage, method) != BID_FUNCTION_APPLY) return NULL;
    return vm->funcs + id;
}

/* Only for an array already checked by try_array_return. A miss, including
 * a negative property name, must execute the original property lookup. */
IBEX_ALWAYS_INLINE int relative_element(
    const VmState *vm, uint8_t *cage, const FuncExecMeta *f, const uint64_t *base,
    uint64_t receiver, double offset, uint64_t *value, int native
) {
    if (f->init_kind != LEAF_RELATIVE_INDEX || (f->aot_fn && !native) || vm->reg_stack_end - base < f->num_regs) return 0;
    double index = offset < 0 ? rd_u32(cage + (uint32_t)receiver + OFF_HDR_EXTRA) + offset : offset;
    if (!(index >= 0 && index <= UINT32_MAX) || (uint32_t)index != index) return 0;
    return packed_element(cage, (uint32_t)receiver | STAG_OBJECT, (uint32_t)index, value);
}

/* @ref LLP 0037.000#12 — the only user of the rest array is the
 * unbound apply builtin. Preserve the wrapper and the selected frame. */
static __attribute__((noinline)) int forward_rest(
    const VmState *vm, uint8_t *cage, const FuncExecMeta *f, const CallFrame *fp,
    uint64_t *regs, uint64_t *target, uint64_t *value
) {
    uint32_t packed;
    if (fp->argc != 3 || regs[0] >= FIRST_TAG_BITS || vm->gc_stress ||
        (fp->closure & PTAG_MASK) != PTAG_OBJECT || !pack_sv_noalloc(regs[2], &packed) || packed == SV_EMPTY ||
        fp + 1 >= vm->frames_end) return 0;
    const uint64_t *base = regs + fp->num_regs;
    const FuncExecMeta *child = forwarded_target(vm, cage, f, fp->closure, regs[1], base, target);
    if (!child) return 0;
    if (regs[2] < FIRST_TAG_BITS && relative_element(vm, cage, child, base, regs[1], u64_to_f64(regs[2]), value, f->aot_fn != NULL))
        return 2;
    return 1;
}

#ifdef IBEX_RELATIVE_PROOF
#include "dispatch_relative.h"
#endif

static int relative_getter(
    const VmState *vm, uint8_t *cage, const FuncExecMeta *f, const CallFrame *pending,
    const uint64_t *base, uint64_t closure, uint64_t receiver, uint64_t *value
) {
    if (vm->frames_end - pending < 3 || (receiver & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *slot = own_inline_slot(cage + (uint32_t)receiver, f->ics);
    if (!slot) return 0;
    uint32_t array = rd_u32(slot);
    if (!array || (array & STAG_MASK) != STAG_OBJECT) return 0;
    const uint8_t *cl = cage + (uint32_t)closure;
    uint8_t idx = (uint8_t)f->init_data;
    if ((rd_u32(cl) >> 16) <= idx) return 0;
    uint32_t cell = rd_u32(cl + OFF_CL_UPVALS + idx * 4u);
    if ((cell & STAG_MASK) != STAG_CELL) return 0;
    cell &= ~STAG_MASK;
    if (!cell || cage[cell] != CELL_UPVAL_CELL) return 0;
    uint32_t sv = rd_u32(cage + cell + OFF_UPVAL_VALUE);
    if (!sv || (sv & STAG_MASK) != STAG_OBJECT) return 0;
    uint64_t wrapper = PTAG_OBJECT | sv, arg = PTAG_OBJECT | array, target;
    uint32_t id = forwarded_closure_id(vm, wrapper);
    if (id == UINT32_MAX) return 0;
    const FuncExecMeta *wrap = vm->funcs + id;
    base += f->num_regs;
    if (!wrap->code || wrap->init_kind != LEAF_REST_APPLY || (wrap->aot_fn && !f->aot_fn) ||
        wrap->num_regs < 3 || vm->reg_stack_end - base < wrap->num_regs) return 0;
    base += wrap->num_regs;
    const FuncExecMeta *child = forwarded_target(vm, cage, wrap, wrapper, arg, base, &target);
    return child && relative_element(vm, cage, child, base, arg, (int8_t)(f->init_data >> 8), value, f->aot_fn != NULL) ? 4 : 0;
}

/* Both the forwarding closure and the child must fit. Only use these
 * caches for a plain object so the lookup itself cannot run guest code. */
IBEX_ALWAYS_INLINE const FuncExecMeta *leaf_child(
    const VmState *vm, uint8_t *cage, uint64_t receiver, const FuncExecMeta *f,
    const Pic4 *method_ic, uint32_t kind, const CallFrame *pending, const uint64_t *base
) {
    uint64_t method;
    if (pending + 1 >= vm->frames_end || cage[(uint32_t)receiver] != CELL_OBJECT ||
        !inline_pic_get_obj(vm, cage, receiver, method_ic, &method)) return NULL;
    uint32_t id = forwarded_closure_id(vm, method);
    if (id == UINT32_MAX) return NULL;
    const FuncExecMeta *child = vm->funcs + id;
    return child->code && (!child->aot_fn || f->aot_fn) && child->init_kind == kind &&
        (size_t)(vm->reg_stack_end - base) >= (size_t)f->num_regs + child->num_regs ? child : NULL;
}

static __attribute__((noinline)) int view_advance(
    const VmState *vm, uint8_t *cage, uint8_t *obj, const FuncExecMeta *f, uint64_t *out,
    uint8_t *memo, uint64_t value
) {
    int write = f->init_kind == LEAF_WRITE_ADVANCE;
    const Pic4 *ics = f->ics + write;
    uint8_t *field = leaf_slot(cage, obj, ics);
    uint8_t *pos = leaf_slot(cage, obj, ics + 4);
    if (!field || !pos || pos != leaf_slot(cage, obj, ics + 2)) return 0;
    uint32_t ptr = rd_u32(field), index = rd_u32(pos);
    if (!ptr || (ptr & STAG_MASK) != STAG_OBJECT || cage[ptr] != CELL_OBJECT ||
        (index & STAG_MASK) != STAG_SMI || index > INT32_MAX - (f->init_data << 3)) return 0;
    uint64_t view = PTAG_OBJECT | ptr, method;
    if (!inline_pic_get_obj(vm, cage, view, ics + 1, &method)) return 0;
    uint32_t id = direct_view_id(vm, method);
    if (write) {
        if (id < BID_DATAVIEW_SET_INT8 || id > BID_DATAVIEW_SET_FLOAT64) return 0;
    } else if (id < BID_DATAVIEW_GET_INT8 || id > (memo ? BID_DATAVIEW_GET_UINT16 : BID_DATAVIEW_GET_FLOAT64)) {
        return 0;
    }
    /* A successful native access cannot run guest code. The second read
     * sees the original SMI. No operation can fail after a buffer store. */
    uint64_t args[2] = { f64_to_u64((double)(index >> 3)), value };
    if (!ibex_try_call_dataview_fast(vm, cage, id, view, args, 1u + write, out)) return 0;
    index += f->init_data << 3;
    memcpy(pos, &index, 4);
    if (memo) {
        /* Only 8/16-bit integer getters can reach this store. */
        uint32_t packed = ((uint32_t)(int32_t)u64_to_f64(*out) << 3) | STAG_SMI;
        memcpy(memo, &packed, 4);
    }
    return 1;
}

static __attribute__((noinline)) int try_leaf_method(
    const VmState *vm, uint8_t *cage, const FuncExecMeta *f, uint64_t closure, uint64_t receiver,
    uint64_t *out, uint32_t budget, const CallFrame *pending, const uint64_t *base
) {
    if ((receiver & PTAG_MASK) != PTAG_OBJECT) return 0;
    uint8_t *obj = cage + (uint32_t)receiver;
    if (f->init_kind == LEAF_INDEXED) {
        const uint8_t *array = own_inline_slot(obj, f->ics);
        const uint8_t *key = own_inline_slot(obj, f->ics + 1);
        if (!array || !key) return 0;
        uint32_t index = rd_u32(key);
        return (index & STAG_MASK) == STAG_SMI && (int32_t)index >= 0 &&
            packed_element(cage, rd_u32(array), index >> 3, out);
    }
    if (rd_u32(obj) & (FLAG_FROZEN | FLAG_IMMUTABLE_PROTO | FLAG_NON_EXTENSIBLE)) return 0;
    if (f->init_kind == LEAF_READ_ADVANCE) return view_advance(vm, cage, obj, f, out, NULL, 0);
    uint8_t *dest = leaf_slot(cage, obj, f->ics);
    if (!dest || rd_u32(dest) == SV_EMPTY) return 0;
    const uint8_t *cl = cage + (uint32_t)closure;
    if ((rd_u32(cl) >> 16) <= f->init_data) return 0;
    uint32_t cell = rd_u32(cl + OFF_CL_UPVALS + f->init_data * 4u);
    if ((cell & STAG_MASK) != STAG_CELL) return 0;
    cell &= ~STAG_MASK;
    if (!cell || cage[cell] != CELL_UPVAL_CELL) return 0;
    uint32_t n = rd_u32(cage + cell + OFF_UPVAL_VALUE);
    if ((n & STAG_MASK) != STAG_SMI) return 0;
    if (f->init_kind == LEAF_MEMO_READ) {
        uint32_t current = rd_u32(dest);
        if ((current & STAG_MASK) != STAG_SMI) return 0;
        if (current != n) {
            *out = unpack_sv(cage, current);
            return 1;
        }
        if (budget <= 2 || dest != leaf_slot(cage, obj, f->ics + 2)) return 0;
        const FuncExecMeta *child = leaf_child(vm, cage, receiver, f, f->ics + 1, LEAF_READ_ADVANCE, pending, base);
        return child && view_advance(vm, cage, obj, child, out, dest, 0) ? 2 : 0;
    }
    memcpy(dest, &n, 4);
    *out = ETAG_UNDEFINED;
    return 1;
}
#endif

/* @ref LLP 0037.000#42 — commit only a completely proven return.
 * Keep the real frame and original argument vector intact on a miss. */
int ibex_aot_try_forward_rest(VmState *vm, CallFrame *fp, uint64_t *out) {
#if defined(IBEX_VERIFIED_METHODS) || defined(IBEX_AOT_CHECKED_METHODS)
    const FuncExecMeta *f = vm->funcs + fp->fn_id;
    uint64_t target, value;
    if (f->init_kind == LEAF_REST_APPLY && f->aot_fn && vm->fuel_budget_left > 2u &&
        forward_rest(vm, vm->cage_base, f, fp, fp->regs, &target, &value) == 2) {
        vm->fuel_budget_left -= 2u;
        *out = value;
        return 1;
    }
#else
    (void)vm; (void)fp; (void)out;
#endif
    return 0;
}

#if defined(IBEX_VERIFIED_METHODS) || defined(IBEX_AOT_CHECKED_METHODS)
#define IBEX_INTERP_LIMIT_GUARD IBEX_AOT_LIMIT
#endif

#ifdef IBEX_INTERP_LIMIT_GUARD
/* @ref LLP 0007.019#2.2 — only follow present own data slots. All
 * temporaries stay private until the last check succeeds. */
IBEX_ALWAYS_INLINE uint32_t aot_field_object(uint8_t *cage, uint32_t receiver, const Pic4 *ic) {
    uint8_t *slot = own_inline_slot(cage + receiver, ic);
    if (!slot) return 0;
    uint32_t sv;
    memcpy(&sv, slot, 4);
    return (sv & STAG_MASK) == STAG_OBJECT ? sv : 0;
}

/* @ref LLP 0007.019#2.2 — only own data fields and a live numeric limit. */
IBEX_ALWAYS_INLINE int aot_within_limit(
    VmState *vm, uint8_t *cage, const Pic4 *ics, uint32_t receiver, uint64_t arg
) {
    if (arg >= FIRST_TAG_BITS) return 0;
    const uint8_t *slot = own_inline_slot(cage + receiver, ics);
    if (!slot) return 0;
    uint32_t pos, shape;
    memcpy(&pos, slot, 4);
    if ((pos & STAG_MASK) != STAG_SMI) return 0;
    uint32_t owner = aot_field_object(cage, receiver, ics + 1);
    if (!owner) return 0;
    uint8_t *child = cage + owner;
    uint64_t len;
    if (*child != CELL_OBJECT) return 0;
    memcpy(&shape, child + 4, 4);
    const PicEntry *e = ics[2].entries;
    if (shape == e->shape_id && (e->kind_epoch & 0xffu) == PIC_DATAVIEW_BYTE_LEN) {
        if (shape != vm->dataview_shape_id ||
            ibex_try_getter_entry(vm, cage, child, e, &len) != 1) return 0;
    } else if (!inline_pic_get_own_props(cage, owner, ics + 2, &len)) return 0;
    return len < FIRST_TAG_BITS && u64_to_f64(len) >= (double)((int32_t)pos >> 3) + u64_to_f64(arg);
}

static __attribute__((noinline)) int try_limit_return(
    VmState *vm, uint8_t *cage, const FuncExecMeta *f, uint64_t receiver, uint64_t arg, uint32_t budget,
    const CallFrame *pending, const uint64_t *base
) {
    if (budget <= 1u || vm->gc_stress || (receiver & PTAG_MASK) != PTAG_OBJECT) return 0;
    if (f->init_kind == IBEX_INTERP_LIMIT_GUARD) return aot_within_limit(vm, cage, f->ics, (uint32_t)receiver, arg);
    uint8_t *obj = cage + (uint32_t)receiver;
    if (budget <= 2u || arg >= FIRST_TAG_BITS ||
        (rd_u32(obj) & (FLAG_FROZEN | FLAG_IMMUTABLE_PROTO | FLAG_NON_EXTENSIBLE))) return 0;
    const FuncExecMeta *child = leaf_child(vm, cage, receiver, f, f->ics, IBEX_INTERP_LIMIT_GUARD, pending, base);
    uint64_t size = f64_to_u64((double)f->init_data), unused;
    if (!child || !aot_within_limit(vm, cage, child->ics, (uint32_t)receiver, size)) return 0;
    return view_advance(vm, cage, obj, f, &unused, NULL, arg) ? 2 : 0;
}
#endif

/* @ref LLP 0037.000#45 — no child or cursor is published on failure.
 * The VM and compiled callers share the checks on the actual backing store. */
uint32_t ibex_aot_try_checked_method(
    VmState *vm, CallFrame *caller, uint64_t closure, uint64_t receiver, uint64_t arg,
    uint32_t id, uint32_t budget, uint64_t *out
) {
#if defined(IBEX_VERIFIED_METHODS) || defined(IBEX_AOT_CHECKED_METHODS)
    if (budget <= 1u || vm->gc_stress || vm->aot_depth + 2u > IBEX_AOT_MAX_DEPTH ||
        caller + 1 >= vm->frames_end || id >= vm->num_funcs ||
        forwarded_closure_id(vm, closure) != id) return 0;
    const FuncExecMeta *f = vm->funcs + id;
    const uint64_t *base = caller->regs + caller->num_regs;
    if (!f->code || !f->aot_fn || vm->reg_stack_end - base < f->num_regs) return 0;
    /* @ref LLP 0037.000#54 — the wrapper's two children share one stack window. */
    if (f->init_kind == LEAF_RELATIVE_GETTER) {
        if (budget <= 4u || vm->aot_depth + 3u > IBEX_AOT_MAX_DEPTH) return 0;
        if (!relative_getter(vm, vm->cage_base, f, caller + 1, base, closure, receiver, out)) return 0;
#ifdef IBEX_RELATIVE_PROOF
        remember_relative(vm, f, (uint32_t)closure);
#endif
        return 4;
    }
    if (f->init_kind == IBEX_INTERP_LIMIT_GUARD || f->init_kind == LEAF_WRITE_ADVANCE) {
        uint32_t ticks = try_limit_return(vm, vm->cage_base, f, receiver, arg, budget, caller + 1, base);
        if (ticks) *out = ETAG_UNDEFINED;
        return ticks;
    }
    if (f->init_kind >= LEAF_INDEXED && f->init_kind <= LEAF_MEMO_READ)
        return try_leaf_method(vm, vm->cage_base, f, closure, receiver, out, budget, caller + 1, base);
#else
    (void)vm; (void)caller; (void)closure; (void)receiver; (void)arg; (void)id; (void)budget; (void)out;
#endif
    return 0;
}

#ifdef IBEX_AOT_CHECKED_METHODS
#undef IBEX_INTERP_LIMIT_GUARD
#endif
#if defined(IBEX_VERIFIED_METHODS) && defined(IBEX_ARM64_INTERP_FAST_PATHS)
#define IBEX_REVERSE_PUSH IBEX_AOT_REVERSE_PUSH
/* @ref LLP 0037.000#16 — enter at the saved, unbound Array.push call.
 * @ref LLP 0032.003#2.3 — no calls or collections while copying into
 * packed nursery slots. The original backedge charges the final push. */
static __attribute__((noinline)) uint32_t try_reverse_push(
    const VmState *vm, uint8_t *cage, const FuncExecMeta *f, uint64_t *regs,
    const uint8_t *ip, uint32_t budget
) {
    const uint8_t *read = ip - OP_LEN_GET_BY_VAL;
    uint64_t from = regs[read[OP_OFF_GET_BY_VAL_OBJ]], to = regs[ip[OP_OFF_CALL_THIS1_THIS_R]];
    uint8_t index = read[OP_OFF_GET_BY_VAL_KEY], arg = ip[OP_OFF_CALL_THIS1_A0];
    uint32_t i;
    if (vm->gc_stress || vm->array_push_clean_epoch != vm->proto_epoch ||
        (from & PTAG_MASK) != PTAG_OBJECT || (to & PTAG_MASK) != PTAG_OBJECT || from == to ||
        regs[(uint8_t)(f->init_data >> 16)] != 0 || regs[index] >= UINT64_C(0x41e0000000000000) ||
        !decode_nonnegative_index(u64_to_f64(regs[index]), &i)) return 0;

    const uint8_t *src = cage + (uint32_t)from;
    uint8_t *dst = cage + (uint32_t)to;
    uint32_t sm = rd_u32(src), dm = rd_u32(dst);
    if ((uint8_t)sm != CELL_ARRAY || (sm >> 16) < 1 || (sm >> 16) > 2 ||
        (sm & FLAG_ARRAY_HAS_INDEX_PROPS) || i >= rd_u32(src + OFF_HDR_EXTRA) ||
        (uint8_t)dm != CELL_ARRAY || (dm >> 16) != 1 ||
        (dm & (FLAG_ARRAY_HAS_INDEX_PROPS | FLAG_FROZEN)) ||
        rd_u32(dst + OFF_ARR_PROTO) != vm->array_proto || rd_u32(dst + OFF_ARR_PROPS)) return 0;

    /* A getter may have changed the method between its lookup and the
     * argument read. Future iterations must still see this exact method. */
    uint64_t method;
    if (!inline_pic_get_proto_synth(vm, cage, SYNTH_SHAPE_ARRAY, f->ics + (f->init_data >> 24), &method) ||
        method != regs[ip[OP_OFF_CALL_THIS1_CALLEE]]) return 0;
    uint32_t input = rd_u32(src + OFF_ARR_STORAGE), output = rd_u32(dst + OFF_ARR_STORAGE);
    if (!input || !output || input == output || output - vm->nursery_start >= vm->nursery_size ||
        i >= rd_u32(cage + input + OFF_SVA_LEN)) return 0;
    uint8_t *data = cage + output;
    uint32_t len = rd_u32(dst + OFF_HDR_EXTRA), cap = rd_u32(data + OFF_HDR_EXTRA);
    if (len >= cap || len != rd_u32(data + OFF_SVA_LEN)) return 0;

    uint32_t count = i + 1;
    if (count > cap - len) count = cap - len;
    if (count > budget) count = budget;
    const uint8_t *in = cage + input + OFF_SVA_SLOTS;
    uint8_t *out = data + OFF_SVA_SLOTS + (size_t)len * 4u;
    uint32_t n = 0, last = 0;
    for (; n < count; ++n) {
        uint32_t sv = rd_u32(in + (size_t)(i - n) * 4u);
        if (sv == SV_EMPTY || (sv & STAG_MASK) == STAG_BOXED_DOUBLE) break;
        if (!n && unpack_sv(cage, sv) != regs[arg]) return 0;
        memcpy(out + (size_t)n * 4u, &sv, 4);
        last = sv;
    }
    if (!n) return 0;
    len += n;
    memcpy(data + OFF_SVA_LEN, &len, 4);
    memcpy(dst + OFF_HDR_EXTRA, &len, 4);
    regs[arg] = unpack_sv(cage, last);
    regs[ip[OP_OFF_CALL_THIS1_DST]] = f64_to_u64((double)len);
    regs[index] = f64_to_u64((double)i - (double)n);
    return n;
}
#endif
