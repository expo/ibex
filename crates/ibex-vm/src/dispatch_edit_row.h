/* @ref LLP 0004#byte-edit-distance-rows — a taken numeric header can run the
 * same guarded row as generated C, even when its enclosing function exited. */
#ifdef IBEX_SSA_ABI
#include "dispatch_edit_distance.h"

#include "dispatch_edit_descriptor.h"
#include "dispatch_map_prefix.h"

#ifdef IBEX_AOT_CENSUS
extern void ibex_census_edit_row(VmState *, uint32_t);
extern void ibex_census_field_run(VmState *, uint32_t);
#endif

/* @ref LLP 0037.000#29 — after suspension the interpreter may arrive here
 * from the next backedge or directly at Call2. TRY_CALL_CLOSURE has already
 * resolved the closure and checked both stack limits. No call tick has been
 * spent yet. The exact-module plan certifies Call2, Add and IncAndJLessN. */
static __attribute__((noinline)) uint32_t ibex_resume_field_run(
    VmState *vm, CallFrame *fp, const CallFrame *child, const uint8_t *ip,
    uint64_t *regs, uint32_t budget
) {
    if (budget < 3u || vm->gc_stress || vm->aot_depth >= IBEX_AOT_MAX_DEPTH ||
        fp->mod_id != vm->cur_module_id || fp->fn_id >= vm->num_funcs) return 0;
    const struct AotEditRow *r = vm->aot_edit_rows + fp->fn_id;
    const FuncExecMeta *caller = vm->funcs + fp->fn_id;
    if (r->pc == UINT32_MAX || r->reserved[1] != 1 || !caller->aot_fn || !caller->code ||
        caller->code + r->pc != ip || child->saved_ip != ip + OP_LEN_CALL2 ||
        child->mod_id != fp->mod_id || child->closure != regs[ip[2]]) return 0;
    uint32_t target = r->column | ((uint32_t)r->limit << 8) |
                      ((uint32_t)r->minimum << 16) | ((uint32_t)r->matrix << 24);
    if (child->fn_id != target || target >= vm->num_funcs) return 0;
    const FuncExecMeta *leaf = vm->funcs + target;
    if (!leaf->aot_fn || !leaf->code || !leaf->ics) return 0;
    uint64_t obj = regs[ip[3]], index = regs[ip[4]];
    uint64_t sum = regs[r->previous], limit = regs[r->current];
    if ((obj & PTAG_MASK) != PTAG_OBJECT || !(uint32_t)obj ||
        sum >= FIRST_TAG_BITS || limit >= FIRST_TAG_BITS || index >= FIRST_TAG_BITS) return 0;
    double i = u64_to_f64(index), end = u64_to_f64(limit);
    if (!(i >= 0 && i + 1 < end && end <= 16777216.0) ||
        (uint32_t)i != i || (uint32_t)end != end) return 0;
    uint8_t *record = vm->cage_base + (uint32_t)obj;
    uint32_t shape;
    memcpy(&shape, record + 4, 4);
    if (!shape) return 0;
    const uint8_t *a = own_inline_slot(record, leaf->ics + r->global_ic);
    const uint8_t *b = own_inline_slot(record, leaf->ics + r->method_ic);
    if (!a || !b) return 0;
    uint32_t x, y;
    memcpy(&x, a, 4);
    memcpy(&y, b, 4);
    if ((x & STAG_MASK) != STAG_SMI || (y & STAG_MASK) != STAG_SMI) return 0;

    /* Never borrow the refill tick. Keep the final, possibly untaken
     * backedge in ordinary dispatch. Publish all three written registers. */
    uint32_t n = (uint32_t)end - (uint32_t)i - 1u;
    uint32_t room = (budget - 1u) / 2u;
    if (n > room) n = room;
    double fields = (double)((int32_t)x >> 3) + (double)((int32_t)y >> 3);
    double total = u64_to_f64(sum), last = 0.0;
    for (uint32_t j = 0; j < n; ++j) {
        last = fields + i;
        total += last;
        i += 1.0;
    }
    regs[ip[1]] = f64_to_u64(last);
    regs[r->previous] = f64_to_u64(total);
    regs[ip[4]] = f64_to_u64(i);
#ifdef IBEX_AOT_CENSUS
    ibex_census_field_run(vm, n);
#endif
    return n;
}

static __attribute__((noinline)) uint32_t ibex_run_edit_row(
    VmState *vm, const struct AotEditRow *r, uint64_t *regs, const Pic4 *ics, uint32_t budget
) {
    uint32_t n = ibex_aot_edit_row(
        vm, vm->cage_base, &ics[r->global_ic], &ics[r->method_ic], regs[r->matrix],
        regs[r->query], regs[r->letter], regs[r->column], regs[r->limit],
        regs[r->previous], regs[r->current], &regs[r->minimum], budget, 0);
    if (n) {
        regs[r->column] = f64_to_u64(u64_to_f64(regs[r->column]) + n);
#ifdef IBEX_AOT_CENSUS
        ibex_census_edit_row(vm, n);
#endif
    }
    return n;
}

#include "dispatch_edit_band.h"

/* Each completed column pays its backedge. Redispatch the original comparison
 * with both carried registers updated, including after a partial chunk. */
#define IBEX_TRY_EDIT_ROW() do { \
    if (__builtin_expect(vm->aot_edit_rows != NULL, 0)) { \
        const struct AotEditRow *row_ = &vm->aot_edit_rows[fp->fn_id]; \
        if (row_->pc != UINT32_MAX && (!row_->reserved[1] || row_->reserved[1] == 3u || row_->reserved[1] == 4u)) { \
            const uint8_t *entry_ = vm->funcs[fp->fn_id].code + row_->pc; \
            if (row_->reserved[1] && entry_ == ip) { \
                const uint8_t *exit_ = ibex_edit_band(vm, row_, ip, regs, ics, &budget); \
                if (exit_) NEXT_AT(exit_); \
            } \
            if (entry_ + row_->reserved[0] != ip) break; \
            uint32_t n_ = ibex_run_edit_row(vm, row_, regs, ics, budget); \
            if (n_) { \
                budget -= n_; \
                const uint8_t *header_ = ip; \
                NEXT_AT(header_); \
            } \
        } \
    } \
} while (0)
#else
#define IBEX_TRY_EDIT_ROW() ((void)0)
#define IBEX_TRY_MAP_PREFIX() ((void)0)
#endif
