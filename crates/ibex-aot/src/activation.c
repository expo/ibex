/* @ref LLP 0037.000#93 — keep a recipe across calls, never a live C pointer.
 * Check the generation before dereferencing any saved cage offset. A method
 * can change without a shape transition, so reload its current value too. */
#ifndef IBEX_ACTIVATION_BINDINGS
#define IBEX_ACTIVATION_BINDINGS
extern uint64_t ibex_aot_layout_epoch(const VmState *);

typedef struct {
    uint32_t holder, storage, offset, value;
} ActMethod;

typedef struct {
    uint64_t epoch;
    uint32_t shape, meta, binding;
    ActMethod method;
} ActReceiver;

typedef struct {
    ActReceiver base;
    ActMethod child, read;
    uint32_t view, index, memo, step, data, data_shape;
} ActAdvance;

typedef struct {
    ActReceiver base;
    uint32_t field, next;
} ActReset;

IBEX_ALWAYS_INLINE int act_live(const uint8_t *c, const ActMethod *m) {
    return (!m->storage || rd_u32(c + m->holder + OFF_OBJ_OVERFLOW) == m->storage)
        && rd_u32(c + m->offset) == m->value;
}

static int act_method(const VmState *vm, uint32_t shape, const Pic4 *pic, ActMethod *m) {
    const PicEntry *p = pic->entries;
    const uint8_t *c = vm->cage_base;
    if (p->shape_id != shape || !shape || (p->kind_epoch >> 8) != (vm->proto_epoch & 0xffffffu)
        || !p->aux_u32) return 0;
    m->holder = p->aux_u32;
    if ((uint8_t)p->kind_epoch == PIC_PROTO_OVERFLOW) {
        m->storage = rd_u32(c + m->holder + OFF_OBJ_OVERFLOW);
        if (!m->storage || p->slot >= rd_u32(c + m->storage + OFF_SVA_LEN)) return 0;
        m->offset = m->storage + OFF_SVA_SLOTS;
    } else if ((uint8_t)p->kind_epoch == PIC_PROTO_INLINE) {
        m->storage = 0;
        m->offset = m->holder + OFF_OBJ_SLOTS;
    } else return 0;
    m->offset += 4u * p->slot;
    m->value = rd_u32(c + m->offset);
    return m->value && (m->value & STAG_MASK) == STAG_OBJECT;
}

static int act_field(const Pic4 *ic, const ActReceiver *b, uint32_t *slot) {
    const PicEntry *p = ic->entries;
    if (p->shape_id != b->shape) return 0;
    uint32_t kind = (uint8_t)p->kind_epoch, cap = b->meta >> 16;
    if (kind != PIC_OWN_INLINE && kind != PIC_OWN_OVERFLOW) return 0;
    uint32_t base = kind == PIC_OWN_INLINE ? 0 : p->aux_u32;
    if (base >= cap || p->slot >= cap - base) return 0;
    *slot = base + p->slot;
    return 1;
}

IBEX_ALWAYS_INLINE int act_matches(const VmState *vm, const uint8_t *o, uint64_t epoch, const ActReceiver *b) {
    return b->shape && b->epoch == epoch && rd_u32(o) == b->meta
        && rd_u32(o + OFF_HDR_EXTRA) == b->shape && act_live(vm->cage_base, &b->method);
}

static int act_bind(const VmState *vm, CallFrame *fp, const uint8_t *o, uint64_t epoch,
    const Pic4 *ic, uint32_t id, uint32_t kind, ActReceiver *b) {
    uint32_t meta = rd_u32(o), mask = 255u;
    if (kind != IBEX_INDEXED) mask |= FLAG_FROZEN | FLAG_IMMUTABLE_PROTO | FLAG_NON_EXTENSIBLE;
    if ((meta & mask) != CELL_OBJECT || epoch == UINT64_MAX || id >= vm->num_funcs ||
        vm->gc_stress || vm->aot_depth >= IBEX_AOT_MAX_DEPTH || vm->frames_end - fp <= 1) return 0;
    b->shape = rd_u32(o + OFF_HDR_EXTRA);
    b->meta = meta;
    b->epoch = epoch;
    if (!act_method(vm, b->shape, ic, &b->method)) return 0;
    const uint8_t *c = vm->cage_base, *cl = c + b->method.value;
    const FuncExecMeta *f = vm->funcs + id;
    if (*cl != CELL_CLOSURE || rd_u32(cl + OFF_HDR_EXTRA) != id ||
        rd_u32(cl + OFF_CL_MOD_ID) != vm->cur_module_id || !f->code ||
        f->init_kind != kind || (f->flags & FUNC_FLAG_CLASS_CTOR) ||
        vm->reg_stack_end - (fp->regs + fp->num_regs) < f->num_regs) return 0;
    if (kind == IBEX_INDEXED) return 1;
    if (rd_u32(cl) >> 16 <= f->init_data) return 0;
    b->binding = b->method.value + OFF_CL_UPVALS + 4u * f->init_data;
    return 1;
}

// SetClosureUpval may replace a cell while keeping the closure identity.
// Only its slot is stable. Check both the current cell and its contents.
IBEX_ALWAYS_INLINE int act_smi(const uint8_t *c, const ActReceiver *b, uint32_t *out) {
    uint32_t cell = rd_u32(c + b->binding);
    if ((cell & STAG_MASK) != STAG_CELL || cell == STAG_CELL || c[cell & ~STAG_MASK] != CELL_UPVAL_CELL) return 0;
    *out = rd_u32(c + (cell & ~STAG_MASK) + OFF_UPVAL_VALUE);
    return (*out & STAG_MASK) == STAG_SMI;
}

static __attribute__((noinline,unused)) int act_bind_advance(const VmState *vm, CallFrame *fp,
    const uint8_t *o, uint64_t epoch, const Pic4 *ic, uint32_t id, ActAdvance *result) {
    ActAdvance t = {0};
    if (!act_bind(vm, fp, o, epoch, ic, id, IBEX_MEMO_READ, &t.base) ||
        vm->aot_depth + 2 > IBEX_AOT_MAX_DEPTH || vm->frames_end - fp <= 2) return 0;
    const FuncExecMeta *f = vm->funcs + id;
    const uint8_t *c = vm->cage_base;
    if (!act_method(vm, t.base.shape, f->ics + 1, &t.child)) return 0;
    const uint8_t *cl = c + t.child.value;
    uint32_t kid = rd_u32(cl + OFF_HDR_EXTRA);
    if (*cl != CELL_CLOSURE || kid >= vm->num_funcs || rd_u32(cl + OFF_CL_MOD_ID) != vm->cur_module_id) return 0;
    const FuncExecMeta *child = vm->funcs + kid;
    if (!child->code || child->init_kind != IBEX_READ_ADVANCE || (child->flags & FUNC_FLAG_CLASS_CTOR)
        || vm->reg_stack_end - (fp->regs + fp->num_regs) < child->num_regs + f->num_regs) return 0;
    uint32_t store;
    if (!act_field(f->ics, &t.base, &t.memo) || !act_field(f->ics + 2, &t.base, &store) ||
        t.memo != store || !act_field(child->ics, &t.base, &t.view) ||
        !act_field(child->ics + 2, &t.base, &t.index) || !act_field(child->ics + 4, &t.base, &store) ||
        t.index != store) return 0;
    t.step = child->init_data << 3;
    t.data = rd_u32(o + OFF_OBJ_SLOTS + 4u * t.view);
    if (!t.data || (t.data & STAG_MASK) || c[t.data] != CELL_OBJECT) return 0;
    t.data_shape = rd_u32(c + t.data + OFF_HDR_EXTRA);
    if (!act_method(vm, t.data_shape, child->ics + 1, &t.read)) return 0;
    const uint8_t *nf = c + t.read.value;
    if (*nf != CELL_NATIVE_FN || rd_u32(nf + OFF_HDR_EXTRA) != BID_DATAVIEW_GET_UINT8 ||
        (rd_u32(nf) & FLAG_NF_BOUND_PTR) || rd_u32(nf + OFF_NF_BOUND_CAP)) return 0;
    *result = t;
    return 1;
}

IBEX_ALWAYS_INLINE int act_advance(VmState *vm, CallFrame *fp, uint64_t receiver, const Pic4 *ic,
    uint32_t id, ActAdvance *t, uint64_t *out) {
    if ((receiver & PTAG_MASK) != PTAG_OBJECT) return 0;
    uint8_t *c = vm->cage_base, *o = c + (uint32_t)receiver, *slots = o + OFF_OBJ_SLOTS;
    uint64_t epoch = ibex_aot_layout_epoch(vm);
    if (!act_matches(vm, o, epoch, &t->base) || !act_live(c, &t->child) || !act_live(c, &t->read) ||
        rd_u32(slots + 4u * t->view) != t->data || rd_u32(c + t->data + OFF_HDR_EXTRA) != t->data_shape) {
        if (!act_bind_advance(vm, fp, o, epoch, ic, id, t)) return 0;
    }
    uint32_t word, index = rd_u32(slots + 4u * t->index);
    if (!act_smi(c, &t->base, &word) || word != rd_u32(slots + 4u * t->memo) ||
        (index & STAG_MASK) != STAG_SMI || index > INT32_MAX - t->step) return 0;
    // Check attachment and both extents on every read, including after a callback.
    uint64_t offset = f64_to_u64((double)(index >> 3));
    if (!ibex_try_call_dataview_fast(vm, c, BID_DATAVIEW_GET_UINT8, PTAG_OBJECT | t->data, &offset, 1, out)) return 0;
    uint32_t next = index + t->step, byte = ((uint32_t)u64_to_f64(*out) << 3) | STAG_SMI;
    memcpy(slots + 4u * t->index, &next, 4);
    memcpy(slots + 4u * t->memo, &byte, 4);
    return 1;
}

IBEX_ALWAYS_INLINE int act_reset(VmState *vm, CallFrame *fp, uint64_t receiver, const Pic4 *ic,
    uint32_t id, ActReset *t, uint64_t *out, const Pic4 *read) {
    if ((receiver & PTAG_MASK) != PTAG_OBJECT) return 0;
    uint8_t *c = vm->cage_base, *o = c + (uint32_t)receiver, *slots = o + OFF_OBJ_SLOTS;
    uint64_t epoch = ibex_aot_layout_epoch(vm);
    if (!act_matches(vm, o, epoch, &t->base)) {
        ActReset b;
        if (!act_bind(vm, fp, o, epoch, ic, id, IBEX_STORE_CAPTURE, &b.base) ||
            !act_field(vm->funcs[id].ics, &b.base, &b.field) ||
            !act_field(read, &b.base, &b.next) || b.next == b.field) return 0;
        *t = b;
    }
    uint32_t value, next = rd_u32(slots + 4u * t->next);
    if (!act_smi(c, &t->base, &value) || (next & STAG_MASK) || !next) return 0;
    memcpy(slots + 4u * t->field, &value, 4);
    *out = PTAG_OBJECT | next;
    return 1;
}

typedef struct {
    ActReceiver base;
    uint32_t index, array;
    uint64_t getter;
} ActIndex;

static __attribute__((noinline,unused)) int act_bind_index(const VmState *vm, CallFrame *fp,
    const uint8_t *o, uint64_t epoch, const Pic4 *ic, uint32_t id, ActIndex *result,
    uint64_t getter, int (*accept)(const VmState *, uint32_t)) {
    ActIndex t = {0};
    if (!act_bind(vm, fp, o, epoch, ic, id, IBEX_INDEXED, &t.base)) return 0;
    const uint8_t *cl = vm->cage_base + (uint32_t)getter;
    uint32_t gid = rd_u32(cl + OFF_HDR_EXTRA);
    if (*cl != CELL_CLOSURE || rd_u32(cl + OFF_CL_MOD_ID) != vm->cur_module_id ||
        gid >= vm->num_funcs || !accept(vm, gid)) return 0;
    const FuncExecMeta *f = vm->funcs + id, *g = vm->funcs + gid;
    uint32_t index;
    if (!g->code || vm->reg_stack_end - (fp->regs + fp->num_regs) < g->num_regs ||
        !act_field(f->ics, &t.base, &t.array) || !act_field(f->ics + 1, &t.base, &t.index) ||
        !act_field(g->ics, &t.base, &index) || index != t.index) return 0;
    t.getter = getter;
    *result = t;
    return 1;
}

IBEX_ALWAYS_INLINE int act_index(VmState *vm, CallFrame *fp, uint64_t receiver, const Pic4 *ic,
    uint32_t id, ActIndex *t, uint64_t *out, int (*accept)(const VmState *, uint32_t)) {
    if ((receiver & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *c = vm->cage_base, *o = c + (uint32_t)receiver;
    uint64_t getter;
    if (*o != CELL_OBJECT || ibex_aot_try_mega_get_key(vm, c, o, rd_u32(o + OFF_HDR_EXTRA),
        rd_u32(o) >> 16, UINT32_MAX, &getter) != 2) return 0;
    uint64_t epoch = ibex_aot_layout_epoch(vm);
    if (getter != t->getter || !act_matches(vm, o, epoch, &t->base)) {
        if (!act_bind_index(vm, fp, o, epoch, ic, id, t, getter, accept)) return 0;
    }
    // A nonnegative integer proves 0 < index + 1. The getter and method
    // both read that exact own slot, with no intervening effects.
    const uint8_t *slots = o + OFF_OBJ_SLOTS, *data;
    uint32_t pos = rd_u32(slots + 4u * t->index), array = rd_u32(slots + 4u * t->array), len;
    if ((pos & STAG_MASK) != STAG_SMI || pos > INT32_MAX || !array || (array & STAG_MASK) ||
        !vf_dense(vm, PTAG_OBJECT | array, &len, &data) || (pos >> 3) >= len) return 0;
    uint32_t sv = rd_u32(data + 4u * (pos >> 3));
    if (!sv || (sv & STAG_MASK)) return 0;
    *out = PTAG_OBJECT | sv;
    return 1;
}
#endif
