/* @ref LLP 0037.000#95 — specialize the dependency locations after a complete
 * checked getter. SetClosureUpval can replace even a direct capture.
 * Reload each link before trusting the checked closure identities. */
static int relative_method_slots(
    const uint8_t *cage, const PicEntry *e, uint32_t epoch, uint32_t proto,
    uint32_t closure, uint32_t *slot, uint32_t *method
) {
    if (e->shape_id != SYNTH_SHAPE_FUNCTION || e->kind_epoch != ((epoch << 8) | PIC_PROTO_INLINE) ||
        e->aux_u32 != proto || rd_u32(cage + closure + OFF_CL_PROPS) ||
        rd_u32(cage + closure + OFF_CL_PROTO) != proto ||
        e->slot >= rd_u32(cage + proto) >> 16) return 0;
    *slot = proto + OFF_OBJ_SLOTS + e->slot * 4u;
    *method = rd_u32(cage + *slot);
    return *method && !(*method & STAG_MASK) && !(rd_u32(cage + *method) & FLAG_NF_BOUND_PTR);
}

static int relative_own_location(
    const uint8_t *cage, uint32_t obj, const Pic4 *ic, uint32_t *shape, uint32_t *slot, uint32_t *value
) {
    const PicEntry *e = ic->entries;
    *shape = rd_u32(cage + obj + OFF_HDR_EXTRA);
    if (!*shape || e->shape_id != *shape || (uint8_t)e->kind_epoch != PIC_OWN_INLINE ||
        e->slot >= rd_u32(cage + obj) >> 16) return 0;
    *slot = obj + OFF_OBJ_SLOTS + e->slot * 4u;
    *value = rd_u32(cage + *slot);
    return *value && !(*value & STAG_MASK);
}

/* Called immediately after relative_getter succeeds. Admission only narrows
 * its proof to first-way inline methods, with no intervening safepoint. */
static __attribute__((noinline)) void remember_relative(VmState *vm, const FuncExecMeta *f, uint32_t closure) {
    IbexRelativeProof p = {
        .closure = closure, .getter = (uint32_t)(f - vm->funcs), .module = vm->cur_module_id,
        .epoch = vm->proto_epoch, .proto = vm->function_proto, .global = vm->global_obj
    };
    uint8_t *cage = vm->cage_base;
    p.binding = rd_u32(cage + closure + OFF_CL_UPVALS + 4u * (uint8_t)f->init_data) & ~STAG_MASK;
    p.wrapper = rd_u32(cage + p.binding + OFF_UPVAL_VALUE);
    const FuncExecMeta *w = vm->funcs + rd_u32(cage + p.wrapper + OFF_HDR_EXTRA);
    p.selector = rd_u32(cage + p.wrapper + OFF_CL_UPVALS + 4u * (uint8_t)w->init_data);
    const FuncExecMeta *s = vm->funcs + rd_u32(cage + p.selector + OFF_HDR_EXTRA);
    p.choices = rd_u32(cage + p.selector + OFF_CL_UPVALS + 4u * (uint8_t)s->init_data);
    p.index = s->init_data >> 8;
    uint64_t target;
    if (!packed_element(cage, p.choices, p.index, &target)) return;
    p.target = (uint32_t)target;
    const FuncExecMeta *t = vm->funcs + rd_u32(cage + p.target + OFF_HDR_EXTRA);
    uint32_t regs = f->num_regs + w->num_regs + (s->num_regs > t->num_regs ? s->num_regs : t->num_regs);
    if (regs > UINT16_MAX) return;
    p.regs = (uint16_t)regs;
    p.selector_capture = (uint8_t)w->init_data;
    p.choices_capture = (uint8_t)s->init_data;
    if (!relative_method_slots(cage, w->ics->entries, p.epoch, p.proto, p.selector, &p.call_slot, &p.call) ||
        !relative_method_slots(cage, w->ics[1].entries, p.epoch, p.proto, p.target, &p.apply_slot, &p.apply) ||
        !relative_own_location(cage, p.global, s->ics, &p.global_shape, &p.owner_slot, &p.owner)) return;
    p.props = rd_u32(cage + p.owner + OFF_NF_PROPS);
    if (!relative_own_location(cage, p.props, s->ics + 1, &p.props_shape, &p.test_slot, &p.test) ||
        (rd_u32(cage + p.test) & FLAG_NF_BOUND_PTR)) return;
    vm->relative = p;
}

/* The compact PIC passed us the same live getter. Weak offsets expire on
 * heap synchronization, module activation or realm reset. A slot overwrite
 * need not change the shape or prototype epoch, so inspect every dependency. */
int ibex_aot_relative_hit(VmState *vm, CallFrame *fp, uint64_t receiver, uint64_t *out) {
    const IbexRelativeProof *p = &vm->relative;
    if (!p->closure || *out != (PTAG_OBJECT | p->closure) || p->module != vm->cur_module_id || p->getter >= vm->num_funcs ||
        p->epoch != vm->proto_epoch || p->proto != vm->function_proto || p->global != vm->global_obj ||
        vm->fuel_budget_left <= 4u || vm->gc_stress || vm->aot_depth + 3u > IBEX_AOT_MAX_DEPTH ||
        vm->frames_end - fp <= 3 || vm->reg_stack_end - (fp->regs + fp->num_regs) < p->regs ||
        (uint64_t)vm->nursery_ptr + 48u > vm->nursery_end || (receiver & PTAG_MASK) != PTAG_OBJECT) return 0;
    const FuncExecMeta *f = vm->funcs + p->getter;
    uint8_t *cage = vm->cage_base;
    if (!f->code || !f->aot_fn || f->init_kind != LEAF_RELATIVE_GETTER ||
        rd_u32(cage + p->closure + OFF_CL_UPVALS + 4u * (uint8_t)f->init_data) != (p->binding | STAG_CELL) ||
        rd_u32(cage + p->binding + OFF_UPVAL_VALUE) != p->wrapper ||
        rd_u32(cage + p->wrapper + OFF_CL_UPVALS + 4u * p->selector_capture) != p->selector ||
        rd_u32(cage + p->selector + OFF_CL_UPVALS + 4u * p->choices_capture) != p->choices ||
        rd_u32(cage + p->selector + OFF_CL_PROPS) || rd_u32(cage + p->selector + OFF_CL_PROTO) != p->proto ||
        rd_u32(cage + p->target + OFF_CL_PROPS) || rd_u32(cage + p->target + OFF_CL_PROTO) != p->proto ||
        rd_u32(cage + p->call_slot) != p->call || rd_u32(cage + p->apply_slot) != p->apply ||
        rd_u32(cage + p->global + OFF_HDR_EXTRA) != p->global_shape || rd_u32(cage + p->owner_slot) != p->owner ||
        rd_u32(cage + p->owner + OFF_NF_PROPS) != p->props ||
        rd_u32(cage + p->props + OFF_HDR_EXTRA) != p->props_shape || rd_u32(cage + p->test_slot) != p->test) return 0;
    uint64_t target;
    const uint8_t *slot = own_inline_slot(cage + (uint32_t)receiver, f->ics);
    if (!slot || !packed_element(cage, p->choices, p->index, &target) || target != (PTAG_OBJECT | p->target)) return 0;
    uint32_t array = rd_u32(slot);
    if (!array || (array & STAG_MASK)) return 0;
    int32_t offset = (int8_t)(f->init_data >> 8);
    uint32_t index = (offset < 0 ? rd_u32(cage + array + OFF_HDR_EXTRA) : 0u) + offset;
    if (!packed_element(cage, array, index, out)) return 0;
#ifdef IBEX_AOT_CENSUS
    extern void ibex_census_relative_hit(VmState *);
    ibex_census_relative_hit(vm);
#endif
    return 1;
}
