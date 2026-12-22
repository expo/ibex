/* @ref LLP 0003#2 — use the fixed arity helper only on direct calls. */
#if defined(IBEX_JIT) || defined(IBEX_ARM64_INTERP_FAST_PATHS)
extern int ibex_direct_exec(VmState *, uint8_t *, uint64_t, const uint64_t *, uint64_t *);
extern int ibex_direct_replace(VmState *, uint8_t *, uint64_t, const uint64_t *, uint64_t *);
#endif

static inline int dispatch_native_fast(VmState *vm, uint8_t *cage, uint32_t bid,
                                       uint64_t receiver, const uint64_t *args, uint32_t argc,
                                       uint64_t *out) {
#ifdef IBEX_JIT
    if (bid == BID_REGEXP_EXEC && argc == 1 && !vm->no_regexp_route)
        return ibex_direct_exec(vm, cage, receiver, args, out);
    if (bid == BID_STRING_REPLACE && argc == 2 && !vm->no_regexp_route)
        return ibex_direct_replace(vm, cage, receiver, args, out);
#elif defined(IBEX_ARM64_INTERP_FAST_PATHS)
    if (bid == BID_REGEXP_EXEC && argc == 1)
        return ibex_direct_exec(vm, cage, receiver, args, out);
    if (bid == BID_STRING_REPLACE && argc == 2)
        return ibex_direct_replace(vm, cage, receiver, args, out);
#endif
    return ibex_try_call_native_fast(vm, cage, bid, receiver, args, argc, out);
}

#include "dispatch_values.h"
#ifdef IBEX_PGO_CALLS
/* @ref LLP 0037.000#33 — train on the original callee. An unverified
 * direct closure retries this opcode once. Methods never retry a getter. */
extern void ibex_profile_call(VmState *, uint32_t, uint32_t, uint32_t);
static inline void profile_resolved_call(
        VmState *vm, const CallFrame *fp, const uint8_t *last, uint64_t callee, int retries) {
    if (vm->cur_module_id != 0) return;
    uint32_t target = UINT32_MAX;
    if ((callee & PTAG_MASK) == PTAG_OBJECT) {
        const uint8_t *cl = vm->cage_base + (uint32_t)callee;
        if (*cl == CELL_CLOSURE) {
            uint32_t mod, id;
            memcpy(&mod, cl + OFF_CL_MOD_ID, 4);
            memcpy(&id, cl + 4, 4);
            if (mod == 0 && id < vm->num_funcs) {
                const FuncExecMeta *meta = vm->funcs + id;
                if (retries && !meta->code && !(meta->flags & FUNC_FLAG_CLASS_CTOR)) return;
                target = id;
            }
        }
    }
    const uint8_t *code = vm->funcs[fp->fn_id].code;
    ibex_profile_call(vm, fp->fn_id, (uint32_t)(last - code), target);
#ifdef IBEX_PGO_VALUES
    profile_native_target(vm, fp, (uint32_t)(last - code), callee);
#endif
}
#define PROFILE_CALL(value, retry) profile_resolved_call(vm, fp, ip + OP_LENGTHS[*ip] - 1, value, retry)
#else
#define PROFILE_CALL(value, retry) ((void)0)
#endif

#if defined(IBEX_ARM64_INTERP_FAST_PATHS) || defined(IBEX_AOT_CHECKED_METHODS)
/* @ref LLP 0007.001#3.2 — use the method saved before argument evaluation.
 * A coercion or exception can still require ordinary dispatch. */
IBEX_ALWAYS_INLINE uint32_t unbound_native_id(const uint8_t *cage, uint64_t callee) {
    if ((callee & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *fn = cage + (uint32_t)callee;
    uint64_t header;
    memcpy(&header, fn, 8);
    if ((uint8_t)header != CELL_NATIVE_FN) return 0;
    uint32_t bound;
    memcpy(&bound, fn + OFF_NF_BOUND_CAP, 4);
    return bound ? 0 : (uint32_t)(header >> 32);
}

IBEX_ALWAYS_INLINE uint32_t direct_view_id(const VmState *vm, uint64_t callee) {
#ifdef IBEX_JIT
    if (!vm->direct_view) return 0;
#endif
    return unbound_native_id(vm->cage_base, callee);
}
#endif

/* @ref LLP 0007.019#2.2 — both call paths require a present last element.
 * Leave sparse arrays and observable length changes to normal dispatch. */
IBEX_ALWAYS_INLINE int pop_array_element(uint8_t *cage, uint32_t off, uint64_t *out) {
    uint8_t *arr = cage + off;
    uint64_t header;
    memcpy(&header, arr, 8);
    uint32_t meta = (uint32_t)header, len = (uint32_t)(header >> 32), storage;
    if ((meta & (0xffu | FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY) return 0;
    memcpy(&storage, arr + 12, 4);
    if (!storage) return 0;
    if (!len) { *out = ETAG_UNDEFINED; return 1; }
    uint8_t *data = cage + storage;
    uint32_t initialized;
    memcpy(&initialized, data + OFF_SVA_LEN, 4);
    if (len > initialized) return 0;
    --len;
    if ((meta >> 16) == 1) {
        uint8_t *last = data + OFF_SVA_SLOTS + (size_t)len * 4;
        uint32_t sv;
        memcpy(&sv, last, 4);
        if (sv == SV_EMPTY) return 0;
        *out = unpack_sv(cage, sv);
        sv = SV_EMPTY;
        memcpy(last, &sv, 4);
    } else if ((meta >> 16) == 0) {
        double value;
        memcpy(&value, data + OFF_SVA_SLOTS + (size_t)len * 8, 8);
        *out = f64_to_u64(value);
    } else {
        return 0;
    }
    memcpy(data + OFF_SVA_LEN, &len, 4);
    memcpy(arr + 4, &len, 4);
    return 1;
}

/* @ref LLP 0037.000#46 — append only to dense storage with spare capacity.
 * A miss must leave every element and both lengths untouched. */
IBEX_ALWAYS_INLINE int push_array_element(
    VmState *vm, uint8_t *cage, uint32_t off, uint64_t value, uint64_t *out
) {
    if (__builtin_expect(vm->array_push_clean_epoch != vm->proto_epoch, 0)) return 0;
    uint8_t *arr = cage + off;
    uint64_t header;
    memcpy(&header, arr, 8);
    uint32_t meta = (uint32_t)header, len = (uint32_t)(header >> 32), proto, storage;
    if ((meta & (0xffu | FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY) return 0;
    memcpy(&proto, arr + OFF_ARR_PROTO, 4);
    memcpy(&storage, arr + OFF_ARR_STORAGE, 4);
    if (proto != vm->array_proto || !storage) return 0;
    uint8_t *data = cage + storage;
    uint32_t cap;
    memcpy(&cap, data + OFF_HDR_EXTRA, 4);
    if (len >= cap) return 0;
    if ((meta >> 16) == 1) {
        uint32_t sv;
        if (!pack_sv_noalloc(value, &sv)) return 0;
        memcpy(data + OFF_SVA_SLOTS + (size_t)len * 4, &sv, 4);
        check_write_barrier(vm, cage, storage, sv);
    } else if ((meta >> 16) == 0 && value < FIRST_TAG_BITS) {
        memcpy(data + OFF_SVA_SLOTS + (size_t)len * 8, &value, 8);
    } else {
        return 0;
    }
    ++len;
    memcpy(data + OFF_SVA_LEN, &len, 4);
    memcpy(arr + 4, &len, 4);
    *out = f64_to_u64((double)len);
    return 1;
}

/* @ref LLP 0001#8 — only a local, callable closure can use the regular
 * frame entry for forwarded calls. Keep other targets on their own path. */
IBEX_ALWAYS_INLINE uint32_t forwarded_closure_id(const VmState *vm, uint64_t target) {
    if ((target & PTAG_MASK) != PTAG_OBJECT) return UINT32_MAX;
    const uint8_t *cl = vm->cage_base + (uint32_t)target;
    if (*cl != CELL_CLOSURE) return UINT32_MAX;
    uint32_t mod, id;
    memcpy(&mod, cl + OFF_CL_MOD_ID, 4);
    memcpy(&id, cl + 4, 4);
    if (mod != vm->cur_module_id || id >= vm->num_funcs
        || (vm->funcs[id].flags & FUNC_FLAG_CLASS_CTOR)) return UINT32_MAX;
    return id;
}

/* @ref LLP 0037.000#16 — verify at the original call site. Retrying the
 * bytecode can repeat a getter. Falling back to a nested native call
 * skips the guest entry tick and loses the resumable child frame. */
IBEX_ALWAYS_INLINE int verify_forward_entry(VmState *vm, uint32_t id, CallFrame *fp,
                                             const uint8_t *ip, uint32_t budget) {
    if (__builtin_expect(vm->funcs[id].code != NULL, 1)) return 1;
    vm->cur_ip = ip;
    vm->fp = fp;
    vm->fuel_budget_left = budget;
    return ibex_slow_verify_fn(vm, id) != NULL;
}

/* @ref LLP 0001#8 — charge a forwarded guest entry identically on the first and later calls. */
IBEX_ALWAYS_INLINE int verify_forward_target(VmState *vm, uint64_t target, CallFrame *fp,
                                              const uint8_t *ip, uint32_t budget) {
    uint32_t id = forwarded_closure_id(vm, target);
    return id == UINT32_MAX || verify_forward_entry(vm, id, fp, ip, budget);
}

/* @ref LLP 0037.000#43 — same cached trap in the VM and compiled property reads.
 * -1 verification failure, 0 miss, 1 prepared guest frame. */
int ibex_try_push_proxy_get_frame(
    VmState *vm, uint8_t *cage, CallFrame *fp, uint64_t *regs, Pic4 *ics,
    const uint8_t *ret_ip, uint8_t dst, uint8_t call_len, uint64_t proxy_v,
    uint64_t key_v, uint32_t budget, CallFrame **out_nxt
);

/* -1 verification failure, 0 miss, 1 prepared guest frame, 2 native result. */
int ibex_try_bound_fn_fast(
    VmState *vm, uint8_t *cage, CallFrame *fp, uint64_t *regs, Pic4 *ics,
    const uint8_t *ip, uint32_t budget, const uint8_t *ret_ip, uint8_t dst, const uint8_t *nf,
    const uint64_t *call_args, uint32_t call_argc,
    CallFrame **out_nxt, const uint8_t **out_code, uint64_t *out_native_res
);

/* @ref LLP 0007.019#2.2 — the constructor needs the live prototype offset.
 * The compressed object tag is zero, so the slot already holds the offset. */
IBEX_ALWAYS_INLINE int ctor_proto_offset(
    const VmState *vm, const uint8_t *cage, uint32_t props, uint32_t *proto
) {
    const uint8_t *pr = cage + props;
    uint64_t phdr; memcpy(&phdr, pr, 8);
    uint32_t pmeta = (uint32_t)phdr, psh = (uint32_t)(phdr >> 32);
    uint32_t pslot;
    if (!psh) return 0;
    if (vm->ctor_proto_shapes[0] == psh) pslot = vm->ctor_proto_slots[0];
    else if (vm->ctor_proto_shapes[1] == psh) pslot = vm->ctor_proto_slots[1];
    else if (vm->ctor_proto_shapes[2] == psh) pslot = vm->ctor_proto_slots[2];
    else if (vm->ctor_proto_shapes[3] == psh) pslot = vm->ctor_proto_slots[3];
    else return 0;
    if (__builtin_expect(pslot >= (pmeta >> 16), 0)) return 0;
    uint32_t psv; memcpy(&psv, pr + OFF_OBJ_SLOTS + (size_t)pslot * 4u, 4);
#if defined(IBEX_JIT) || defined(IBEX_ARM64_INTERP_FAST_PATHS)
    _Static_assert(STAG_OBJECT == 0u, "compressed object offset");
    if (__builtin_expect((psv & STAG_MASK) != STAG_OBJECT, 0)) return 0;
    *proto = psv;
#else
    uint64_t value = unpack_sv(cage, psv);
    if (__builtin_expect((value & PTAG_MASK) != PTAG_OBJECT, 0)) return 0;
    *proto = (uint32_t)value;
#endif
    return cage[*proto] == CELL_OBJECT;
}

#if defined(IBEX_JIT) || defined(IBEX_ARM64_INTERP_FAST_PATHS)
/* @ref LLP 0007.019#2.2 — matches modules_rt/initializer.rs and modules_rt/interpreter.rs. */
enum { INIT_FORWARD = 1, INIT_FIELDS, INIT_DIRECT };

#ifdef IBEX_JIT
enum {
    INIT_NESTED = 4, INIT_ARGUMENT_FOLD, READ_PROBE,
    INIT_RECORD_UPDATES, INIT_MIXED, INIT_SUPER_PREFIX, APPEND_WRAPPER, APPEND_CALLS,
    INIT_PARENT_CALL, RETURN_APPEND, UNARY_PREDICATE, PRIMITIVE_WRITER,
    FIELD_ARRAY_READ = 17, FORWARD_ARRAY_READ, FIELD_CHOICE, FIELD_EQ, FIELD_NE, FIELD_NOT, FIELD_PUSH,
    FIELD_LT, FIELD_GT, ARG_SELECT, LIMIT_GUARD
};

#if defined(IBEX_JIT) && defined(__aarch64__) && defined(__ENVIRONMENT_MAC_OS_X_VERSION_MIN_REQUIRED__)
int ibex_select_argument(VmState *, uint8_t *, const FuncExecMeta *, uint32_t,
    uint64_t, const CallFrame *, const uint64_t *, const uint64_t *, uint64_t *);
uint32_t ibex_try_field_read(VmState *, uint8_t *, const FuncExecMeta *, uint32_t,
    uint64_t, uint32_t, uint64_t, uint32_t, const CallFrame *, const uint64_t *, uint64_t *);
#endif

#ifdef __x86_64__
#if defined(__unix__) || defined(__APPLE__)
const uint8_t *ibex_resume_parent(VmState *, CallFrame *, const struct ParentMethods *, int *);
#endif
int ibex_parent_terminal(VmState *, CallFrame *, const uint8_t *, int32_t *, int);
const uint8_t *ibex_prepare_parent(VmState *vm, CallFrame *fp, const FuncExecMeta *ctor, int *prepared, uint32_t seen);
#endif

IBEX_ALWAYS_INLINE int can_init_constructor(const FuncExecMeta *f) {
    return f->init_kind == INIT_FORWARD || f->init_kind == INIT_DIRECT || f->init_kind == INIT_NESTED
        || f->init_kind == INIT_MIXED;
}

#endif

/* @ref LLP 0007.019#2.2 — no setter or observable writes can intervene
 * along a full sequence of current inline-add transitions. */
IBEX_ALWAYS_INLINE uint32_t ibex_init_shape(
    VmState *vm, const FuncExecMeta *target, uint32_t shape, uint32_t argc
) {
    uint32_t add = (vm->proto_epoch << 8) | PIC_ADD_INLINE;
    uint32_t mismatch = 0;
    for (uint32_t i = 0; i < argc; ++i) {
        const PicEntry *e = &target->ics[i].entries[0];
        mismatch |= (e->shape_id ^ shape) | (e->kind_epoch ^ add) | (e->slot ^ i);
        shape = e->aux_u32;
        mismatch |= shape == 0;
    }
    return mismatch ? 0 : shape;
}

/* @ref LLP 0007.019#2.2 — validate the transition chain and all argument
 * copies before publishing a single field. */
IBEX_ALWAYS_INLINE uint32_t ibex_init_direct(
    VmState *vm, const FuncExecMeta *ctor, uint8_t *inst, uint32_t shape,
    const uint64_t *args, uint32_t argc
) {
    uint32_t values[8];
    shape = ibex_init_shape(vm, ctor, shape, argc);
    if (!shape) return 0;
    for (uint32_t i = 0; i < argc; ++i) {
        uint64_t v = args[i];
#if defined(__aarch64__) && defined(__ENVIRONMENT_MAC_OS_X_VERSION_MIN_REQUIRED__)
        /* @ref LLP 0007.019#2.2 — check links before numbers in two-field
         * records. Include the alignment bits in both pointer tests. */
        if (argc == 2u) {
            uint64_t tag = v & (PTAG_MASK | STAG_MASK);
            if (tag == PTAG_OBJECT) { values[i] = (uint32_t)v | STAG_OBJECT; continue; }
            if (v == ETAG_NULL) { values[i] = SV_NULL; continue; }
            if (tag == PTAG_STRING) { values[i] = (uint32_t)v | STAG_STRING; continue; }
        }
#endif
        if ((v & PTAG_MASK) == PTAG_CELL || v == ETAG_EMPTY || !pack_sv_noalloc(v, &values[i])) return 0;
    }
    memcpy(inst + OFF_OBJ_SLOTS, values, argc * sizeof values[0]);
    memcpy(inst + 4, &shape, 4);
    return 1;
}

#ifdef IBEX_JIT
/* @ref LLP 0007.019#2.2 — both callers already checked room for a
 * full object. Reserve two spare fields only after both arguments pack. */
IBEX_ALWAYS_INLINE int ibex_init_pair(
    VmState *vm, const FuncExecMeta *ctor, uint8_t *inst, uint32_t shape,
    uint32_t proto, const uint64_t *args
) {
    if (!ibex_init_direct(vm, ctor, inst, shape, args, 2u)) return 0;
    uint32_t meta = CELL_OBJECT | (4u << 16);
    uint64_t links = (uint64_t)proto << 32;
    uint64_t spares = (uint64_t)SV_EMPTY | ((uint64_t)SV_EMPTY << 32);
    memcpy(inst, &meta, 4);
    memcpy(inst + 8, &links, 8);
    memcpy(inst + 24, &spares, 8);
    vm->nursery_ptr += 32u;
    return 1;
}

#if defined(__aarch64__) && defined(__ENVIRONMENT_MAC_OS_X_VERSION_MIN_REQUIRED__)
uint32_t ibex_init_nested(VmState *vm, CallFrame *fp, uint64_t cv);
uint32_t ibex_init_triple(VmState *vm, CallFrame *fp, uint64_t cv, const uint64_t *args);
#endif

int ibex_init_factory(VmState *vm, uint8_t *cage, const FuncExecMeta *f, CallFrame *frame,
                      uint64_t *args, uint64_t *result);

uint32_t ibex_initialize_general(
    VmState *vm, uint8_t *cage, const FuncExecMeta *ctor, uint8_t *inst, uint32_t shape,
    const CallFrame *frame, const uint64_t *args, uint32_t argc, size_t remaining, uint32_t budget
);

/* Keep two-field records in the caller, including the compact JIT helper.
 * With a constant arity both loops and the copy have fixed bounds. */
IBEX_ALWAYS_INLINE uint32_t ibex_try_initialize(
    VmState *vm, uint8_t *cage, const FuncExecMeta *ctor, uint8_t *inst, uint32_t shape,
    const CallFrame *frame, const uint64_t *args, uint32_t argc, size_t remaining, uint32_t budget
) {
    if (argc > 8u || budget <= 1u) return 0;
    if (ctor->init_kind == INIT_DIRECT) {
        if (argc != ctor->num_params) return 0;
        if (argc == 2u) return ibex_init_direct(vm, ctor, inst, shape, args, 2u);
    }
    return ibex_initialize_general(vm, cage, ctor, inst, shape, frame, args, argc, remaining, budget);
}
#endif
#endif
