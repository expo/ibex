//! Inline-cache (`GetById`, `PutById`, `GetGlobalById`, `PutGlobalById`, `GetByVal`,
//! `PutByVal`, `ArrayPush`) C11 emission with intra-basic-block Same-Object `GetById`/`PutById`
//! Shape CSE and cold slow-path outlining.
//!
//! Soundness invariant for Same-Object `GetById`/`PutById` Shape CSE:
//! - Cached `(obj_ptr, obj_hdr)` slots are tracked only within a straight-line basic block
//!   (statically cleared at every label, call, construct, shape-mutating/element/cell store or
//!   delete, jump/return/throw, and whenever the object register is written).
//! - A CSE slot is populated on fast shape-preserving PIC hits (`GetById`, `PIC_OWN_INLINE`/
//!   `PIC_OWN_OVERFLOW` `PutById`) and chained on `PIC_ADD_INLINE` shape transitions (which
//!   first invalidate all other active CSE slots in case of aliased object registers, then
//!   store the updated header with the new shape ID).
//! - Every cold slow path (`EmitCtx::check_slow`, `cold_pic_put_poly`) reachable while a CSE
//!   slot is live resets `_cse_hdr_{slot} = 0u`, so any getter, setter, shape transition,
//!   `valueOf`/`toString`, Proxy trap, or moving GC immediately invalidates the cache before
//!   the next consumer reads or writes the object.
//!
//! @ref LLP 0004#settled-decisions-post-blind-panel — sound AOT IC codegen & CSE

use crate::analyze::{DecodedOp, FuncAnalysis, RegSet, op_use_def};
use crate::emit::EmitCtx;
use crate::pgo_feedback::{IcFeedbackKind, PgoFeedback};
use std::collections::BTreeMap;
use std::fmt::Write;

/// Maximum concurrent Same-Object `GetById` CSE slots tracked in one function.
const MAX_CSE_SLOTS: usize = 16;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) enum CseRole {
    /// First `GetById` or `PutById` on `obj` in a straight-line trace that is reused by at least
    /// one later `GetById` or `PutById` on the same `obj`. Resets `_cse_hdr_{slot} = 0u` before
    /// probing and populates `_cse_o_{slot}` and `_cse_hdr_{slot}` on fast shape-preserving hit.
    Producer(u8),
    /// Subsequent `GetById` or `PutById` on the same `obj` in the same straight-line trace. Skips
    /// `PTAG_OBJECT` / `CELL_OBJECT` / header loads when `_cse_hdr_{slot} != 0u`.
    Consumer(u8),
}

pub(crate) struct GetByIdCsePlan {
    pub num_slots: usize,
    pub roles: Vec<Option<CseRole>>,
    /// Bitmask of CSE slots `(0..num_slots)` that are live across instruction `inst_idx`
    /// and therefore must be invalidated (`_cse_hdr_{s} = 0u`) if `inst_idx` takes a slow path.
    pub active_slots_at: Vec<u16>,
}

impl GetByIdCsePlan {
    pub fn empty(n_insts: usize) -> Self {
        Self {
            num_slots: 0,
            roles: vec![None; n_insts],
            active_slots_at: vec![0; n_insts],
        }
    }
}

/// Emit inline `_cse_hdr_{s} = 0u;` invalidations for every active CSE slot bit in `mask`.
fn emit_cse_inv(out: &mut String, mask: u16, prefix: &str) {
    let mut m = mask;
    while m != 0 {
        let s = m.trailing_zeros();
        m &= m - 1;
        let _ = write!(out, "{prefix}_cse_hdr_{s} = 0u;");
    }
}

/// Emit thin aliases to shared module-independent IC/call/construct runtime helpers in
/// `libibex_aot_rt.a` (`dispatch_aot_helpers.c`), keeping only the per-module leaf fast-path
/// check inline in `{prefix}_compact_call` when `has_dispatch_leaves` is true (`LLP 0024.003` §2.1).
/// @ref LLP 0024.003#21-move-module-independent-aot-compactcold-helpers-into-libibex_aot_rta-cratesibex-vmsrcdispatch_aot_helpersc-dispatch_abih-cratesibex-aotsrcemit_icrs-librs — shared AOT compact helpers
pub(crate) fn emit_cold_ic_helpers(
    out: &mut String,
    prefix: &str,
    has_dispatch_leaves: bool,
    has_dispatch_ctors: bool,
) {
    let _ = writeln!(out, "#define {prefix}_try_mega_get_key ibex_aot_try_mega_get_key");
    let _ = writeln!(
        out,
        "static inline int {prefix}_try_mega_get(const VmState *vm, const uint8_t *cage, const uint8_t *o, uint32_t sh, uint32_t ic, uint16_t atom_id, uint64_t *out_val) {{ return ibex_aot_try_mega_get_key(vm, cage, o, sh, ic, (vm->cur_module_id << 16) | (uint32_t)atom_id, out_val); }}"
    );
    let _ = writeln!(out, "#define {prefix}_cold_pic_get_extra ibex_aot_cold_pic_get_extra");
    let _ = writeln!(out, "#define {prefix}_cold_pic_put_poly ibex_aot_cold_pic_put_poly");
    let _ = writeln!(out, "#define {prefix}_pic_get_synth_cell ibex_aot_pic_get_synth_cell");
    let _ = writeln!(out, "#define {prefix}_compact_get_by_id ibex_aot_compact_get_by_id");
    let _ = writeln!(out, "#define {prefix}_try_put_arr_len ibex_aot_try_put_arr_len");
    let _ = writeln!(out, "#define {prefix}_compact_put_by_id ibex_aot_compact_put_by_id");
    let _ = writeln!(out, "#define {prefix}_compact_get_by_val ibex_aot_compact_get_by_val");
    let _ = writeln!(out, "#define {prefix}_compact_put_by_val ibex_aot_compact_put_by_val");
    let _ = writeln!(out, "#define {prefix}_compact_get_id_slow ibex_aot_compact_get_id_slow");
    let _ = writeln!(
        out,
        "static inline int {prefix}_pic_call_prop_mono(const VmState *vm, const uint8_t *cage, uint64_t ov, const Pic4 *pic, uint64_t *out_callee) {{"
    );
    let _ = writeln!(out, "    const PicEntry *ce = &pic->entries[0]; uint32_t ke = ce->kind_epoch, kd = ke & 0xffu, sv;");
    let _ = writeln!(out, "    if (__builtin_expect((ov & PTAG_MASK) == PTAG_OBJECT, 1)) {{");
    let _ = writeln!(out, "        const uint8_t *o = cage + (uint32_t)ov; uint64_t ohdr; memcpy(&ohdr, o, 8); uint32_t ok = (uint32_t)ohdr & 0xffu;");
    let _ = writeln!(out, "        if (__builtin_expect(ok == CELL_OBJECT, 1)) {{");
    let _ = writeln!(out, "            uint32_t sh = (uint32_t)(ohdr >> 32);");
    let _ = writeln!(out, "            if (__builtin_expect(sh != 0u && ce->shape_id == sh, 1)) {{");
    let _ = writeln!(out, "                if (__builtin_expect(kd == PIC_PROTO_INLINE && (ke >> 8) == (vm->proto_epoch & 0x00ffffffu), 1)) {{ memcpy(&sv, cage + ce->aux_u32 + 16u + (size_t)ce->slot * 4u, 4); if (__builtin_expect((sv & STAG_MASK) == STAG_OBJECT, 1)) {{ *out_callee = PTAG_OBJECT | (uint64_t)(sv & ~7u); return 1; }} }}");
    let _ = writeln!(out, "                else if (kd == PIC_OWN_INLINE && ce->slot < (((uint32_t)ohdr) >> 16)) {{ memcpy(&sv, o + 16u + (size_t)ce->slot * 4u, 4); if (__builtin_expect((sv & STAG_MASK) == STAG_OBJECT, 1)) {{ *out_callee = PTAG_OBJECT | (uint64_t)(sv & ~7u); return 1; }} }}");
    let _ = writeln!(out, "                else if (kd == PIC_PROTO_OVERFLOW && (ke >> 8) == (vm->proto_epoch & 0x00ffffffu)) {{ uint32_t ovf; memcpy(&ovf, cage + ce->aux_u32 + 8u, 4); if (__builtin_expect(ovf != 0u, 1)) {{ uint32_t ovl; memcpy(&ovl, cage + ovf + 8u, 4); if (__builtin_expect(ce->slot < ovl, 1)) {{ memcpy(&sv, cage + ovf + 16u + (size_t)ce->slot * 4u, 4); if (__builtin_expect((sv & STAG_MASK) == STAG_OBJECT, 1)) {{ *out_callee = PTAG_OBJECT | (uint64_t)(sv & ~7u); return 1; }} }} }} }}");
    let _ = writeln!(out, "            }}");
    let _ = writeln!(out, "        }} else if (ok == CELL_ARRAY && ce->shape_id == SYNTH_SHAPE_ARRAY) {{");
    let _ = writeln!(out, "            uint32_t apr, apo; memcpy(&apr, o + 8u, 4); memcpy(&apo, o + 16u, 4);");
    let _ = writeln!(out, "            if (__builtin_expect(apr == vm->array_proto && apo == 0u && kd == PIC_PROTO_INLINE && (ke >> 8) == (vm->proto_epoch & 0x00ffffffu), 1)) {{ memcpy(&sv, cage + ce->aux_u32 + 16u + (size_t)ce->slot * 4u, 4); if (__builtin_expect((sv & STAG_MASK) == STAG_OBJECT, 1)) {{ *out_callee = PTAG_OBJECT | (uint64_t)(sv & ~7u); return 1; }} }}");
    let _ = writeln!(out, "        }}");
    let _ = writeln!(out, "    }} else if ((ov & PTAG_MASK) == PTAG_STRING && ce->shape_id == SYNTH_SHAPE_STRING && kd == PIC_PROTO_INLINE && (ke >> 8) == (vm->proto_epoch & 0x00ffffffu)) {{");
    let _ = writeln!(out, "        memcpy(&sv, cage + ce->aux_u32 + 16u + (size_t)ce->slot * 4u, 4);");
    let _ = writeln!(out, "        if (__builtin_expect((sv & STAG_MASK) == STAG_OBJECT, 1)) {{ *out_callee = PTAG_OBJECT | (uint64_t)(sv & ~7u); return 1; }}");
    let _ = writeln!(out, "    }}");
    let _ = writeln!(out, "    return 0;");
    let _ = writeln!(out, "}}");
    let _ = writeln!(
        out,
        "static __attribute__((always_inline)) inline void {prefix}_fill_undef(uint64_t *dst, uint32_t from, uint32_t to) {{"
    );
    let _ = writeln!(out, "    if (from >= to) return;");
    let _ = writeln!(out, "    uint32_t n = to - from; uint64_t *p = dst + from; uint64_t u = ETAG_UNDEFINED;");
    let _ = writeln!(out, "    /* Barrier keeps Clang LoopIdiomRecognize from lowering short fills into _platform_memset_pattern16 PLT calls. */");
    let _ = writeln!(out, "    while (n >= 8u) {{ p[0]=u; p[1]=u; p[2]=u; p[3]=u; p[4]=u; p[5]=u; p[6]=u; p[7]=u; p += 8; n -= 8u; __asm__ volatile(\"\" : \"+r\"(p) : : \"memory\"); }}");
    let _ = writeln!(out, "    switch (n) {{ case 7: p[6]=u; /* fallthrough */ case 6: p[5]=u; /* fallthrough */ case 5: p[4]=u; /* fallthrough */ case 4: p[3]=u; /* fallthrough */ case 3: p[2]=u; /* fallthrough */ case 2: p[1]=u; /* fallthrough */ case 1: p[0]=u; /* fallthrough */ default: break; }}");
    let _ = writeln!(out, "}}\n");
    if has_dispatch_leaves {
        let _ = writeln!(
            out,
            "static __attribute__((noinline, unused)) int32_t {prefix}_compact_call(VmState *vm, CallFrame *fp, FuncExecMeta *fm, uint32_t pc, uint32_t post_pc, uint64_t cv, uint64_t tv, const uint64_t *args, uint32_t argc, uint8_t dst, uint64_t *out_ret) {{"
        );
        let _ = writeln!(out, "    uint8_t *cage = vm->cage_base;");
        let _ = writeln!(out, "    if (__builtin_expect((cv & PTAG_MASK) == PTAG_OBJECT && argc <= 3u, 1)) {{");
        let _ = writeln!(out, "        const uint8_t *cl = cage + (uint32_t)cv; uint64_t cw0; memcpy(&cw0, cl, 8);");
        let _ = writeln!(out, "        if (__builtin_expect(((uint32_t)cw0 & 0xffu) == CELL_CLOSURE, 1)) {{");
        let _ = writeln!(out, "            uint32_t cl_mod; memcpy(&cl_mod, cl + 20, 4); uint32_t cfid = (uint32_t)(cw0 >> 32);");
        let _ = writeln!(out, "            if (__builtin_expect(cl_mod == vm->cur_module_id && {prefix}_IS_LEAF(cfid) && vm->fuel_budget_left > 1u && vm->aot_depth < IBEX_AOT_MAX_DEPTH && fp + 1 < vm->frames_end && (size_t)(vm->reg_stack_end - (fp->regs + fp->num_regs)) >= 24u, 0)) {{");
        let _ = writeln!(out, "                uint64_t a0 = argc >= 1u ? args[0] : ETAG_UNDEFINED, a1 = argc >= 2u ? args[1] : ETAG_UNDEFINED, a2 = argc >= 3u ? args[2] : ETAG_UNDEFINED;");
        let _ = writeln!(out, "                if ({prefix}_dispatch_fast_leaf(vm, cage, cfid, (uint32_t)cv, tv, a0, a1, a2, out_ret)) {{ vm->fuel_budget_left -= 1u; return DISPATCH_OK; }}");
        let _ = writeln!(out, "            }}");
        let _ = writeln!(out, "        }}");
        let _ = writeln!(out, "    }}");
        let _ = writeln!(out, "    return ibex_aot_compact_call_noleaf(vm, fp, fm, pc, post_pc, cv, tv, args, argc, dst, out_ret);");
        let _ = writeln!(out, "}}\n");
        let _ = writeln!(
            out,
            "static __attribute__((noinline, unused)) int32_t {prefix}_compact_call_reg(VmState *vm, CallFrame *fp, uint64_t cv, uint64_t tv, uint64_t a0, uint64_t a1, uint64_t call_meta, uint64_t *out_ret) {{"
        );
        let _ = writeln!(out, "    uint8_t *cage = vm->cage_base;");
        let _ = writeln!(out, "    if (__builtin_expect((cv & PTAG_MASK) == PTAG_OBJECT, 1)) {{");
        let _ = writeln!(out, "        const uint8_t *cl = cage + (uint32_t)cv; uint64_t cw0; memcpy(&cw0, cl, 8);");
        let _ = writeln!(out, "        if (__builtin_expect(((uint32_t)cw0 & 0xffu) == CELL_CLOSURE, 1)) {{");
        let _ = writeln!(out, "            uint32_t cl_mod; memcpy(&cl_mod, cl + 20, 4); uint32_t cfid = (uint32_t)(cw0 >> 32);");
        let _ = writeln!(out, "            if (__builtin_expect(cl_mod == vm->cur_module_id && {prefix}_IS_LEAF(cfid) && vm->fuel_budget_left > 1u && vm->aot_depth < IBEX_AOT_MAX_DEPTH && fp + 1 < vm->frames_end && (size_t)(vm->reg_stack_end - (fp->regs + fp->num_regs)) >= 24u, 0)) {{");
        let _ = writeln!(out, "                if ({prefix}_dispatch_fast_leaf(vm, cage, cfid, (uint32_t)cv, tv, a0, a1, ETAG_UNDEFINED, out_ret)) {{ vm->fuel_budget_left -= 1u; return DISPATCH_OK; }}");
        let _ = writeln!(out, "            }}");
        let _ = writeln!(out, "        }}");
        let _ = writeln!(out, "    }}");
        let _ = writeln!(out, "    return ibex_aot_compact_call_reg_noleaf(vm, fp, cv, tv, a0, a1, call_meta, out_ret);");
        let _ = writeln!(out, "}}\n");
    } else {
        let _ = writeln!(out, "#define {prefix}_compact_call ibex_aot_compact_call_noleaf");
        let _ = writeln!(out, "#define {prefix}_compact_call_reg ibex_aot_compact_call_reg_noleaf\n");
    }
    if has_dispatch_ctors {
        // @ref LLP 0004#settled-decisions-post-blind-panel — zero-frame fast_ctor nursery helper & wrapper
        let _ = writeln!(
            out,
            "static inline int {prefix}_try_alloc_ctor_inst(VmState *vm, uint8_t *cage, uint64_t cv, uint32_t *out_cfid, uint64_t *out_inst) {{"
        );
        let _ = writeln!(out, "    if (__builtin_expect((cv & PTAG_MASK) != PTAG_OBJECT, 0)) return 0;");
        let _ = writeln!(out, "    const uint8_t *cl = cage + (uint32_t)cv; uint64_t cw0; memcpy(&cw0, cl, 8);");
        let _ = writeln!(out, "    if (__builtin_expect((uint8_t)cw0 != CELL_CLOSURE, 0)) return 0;");
        let _ = writeln!(out, "    uint32_t ish, cpr, cmod; memcpy(&ish, cl + 12u, 4); memcpy(&cpr, cl + 16u, 4); memcpy(&cmod, cl + 20u, 4);");
        let _ = writeln!(out, "    uint32_t cfid = (uint32_t)(cw0 >> 32);");
        let _ = writeln!(out, "    if (__builtin_expect(ish == 0u || cpr == 0u || cmod != vm->cur_module_id || cfid >= vm->num_funcs || !{prefix}_IS_CTOR_LEAF(cfid), 0)) return 0;");
        let _ = writeln!(out, "    const FuncExecMeta *cfm = &vm->funcs[cfid];");
        let _ = writeln!(out, "    if (__builtin_expect(cfm->code == NULL || (cfm->flags & (FUNC_FLAG_NON_CONSTRUCTOR_MASK | FUNC_FLAG_DERIVED_CTOR)) != 0u, 0)) return 0;");
        let _ = writeln!(out, "    if (__builtin_expect(!inline_alloc_ctor_inst(vm, cage, ish, cpr, cfm->ctor_inline_cap, out_inst), 0)) return 0;");
        let _ = writeln!(out, "    *out_cfid = cfid; return 1;");
        let _ = writeln!(out, "}}\n");
        let _ = writeln!(
            out,
            "static __attribute__((noinline, unused)) int32_t {prefix}_compact_construct_fast(VmState *vm, CallFrame *fp, FuncExecMeta *fm, uint32_t pc, uint32_t post_pc, uint64_t cv, const uint64_t *args, uint32_t argc, uint8_t dst, uint64_t *out_ret) {{"
        );
        let _ = writeln!(out, "    uint8_t *cage = vm->cage_base;");
        let _ = writeln!(out, "    if (__builtin_expect(argc <= 4u && vm->fuel_budget_left > 1u && vm->aot_depth < IBEX_AOT_MAX_DEPTH && fp + 1 < vm->frames_end && (size_t)(vm->reg_stack_end - (fp->regs + fp->num_regs)) >= 24u, 1)) {{");
        let _ = writeln!(out, "        uint32_t np0 = vm->nursery_ptr, cfid = 0u; uint64_t inst_v = 0u;");
        let _ = writeln!(out, "        if (__builtin_expect({prefix}_try_alloc_ctor_inst(vm, cage, cv, &cfid, &inst_v), 1)) {{");
        let _ = writeln!(out, "            uint64_t a0 = argc >= 1u ? args[0] : ETAG_UNDEFINED, a1 = argc >= 2u ? args[1] : ETAG_UNDEFINED, a2 = argc >= 3u ? args[2] : ETAG_UNDEFINED, a3 = argc >= 4u ? args[3] : ETAG_UNDEFINED;");
        let _ = writeln!(out, "            if (__builtin_expect({prefix}_dispatch_fast_ctor(vm, cage, cfid, (uint32_t)cv, inst_v, a0, a1, a2, a3, out_ret), 1)) {{");
        let _ = writeln!(out, "                vm->fuel_budget_left -= 1u; if (__builtin_expect((*out_ret & PTAG_MASK) != PTAG_OBJECT, 1)) *out_ret = inst_v; return DISPATCH_OK;");
        let _ = writeln!(out, "            }}");
        let _ = writeln!(out, "            vm->nursery_ptr = np0;");
        let _ = writeln!(out, "        }}");
        let _ = writeln!(out, "    }}");
        let _ = writeln!(out, "    return ibex_aot_compact_construct(vm, fp, fm, pc, post_pc, cv, args, argc, dst, out_ret);");
        let _ = writeln!(out, "}}\n");
    } else {
        let _ = writeln!(out, "#define {prefix}_compact_construct_fast ibex_aot_compact_construct\n");
    }
}

/// Maximum concurrent Same-Object `GetById`/`PutById` CSE slots in `compact_ics` / `frame_backed` functions.
const MAX_COMPACT_CSE_SLOTS: usize = 4;

/// Analyze `fa` for intra-basic-block Same-Object `GetById`/`PutById` Shape CSE opportunities.
/// Reuses slots across disjoint basic blocks via linear-scan coloring so large `frame_backed`
/// switch-heavy functions cover every basic block with at most 4 local pointer/header pairs.
pub(crate) fn plan_get_by_id_cse(
    fa: &FuncAnalysis,
    compact_ics: bool,
    large_unselected: bool,
    feedback: Option<&PgoFeedback>,
) -> GetByIdCsePlan {
    let n = fa.insts.len();
    if (compact_ics && large_unselected) || n == 0 {
        return GetByIdCsePlan::empty(n);
    }

    // Track candidate groups: (producer_idx, last_consumer_idx, consumer_indices).
    struct Candidate {
        prod_idx: usize,
        consumers: Vec<usize>,
    }

    let mut candidates: Vec<Candidate> = Vec::new();
    // Active object register -> index into `candidates`.
    let mut active: BTreeMap<u8, usize> = BTreeMap::new();

    for (idx, inst) in fa.insts.iter().enumerate() {
        if fa.label_pcs.contains(&inst.pc) {
            active.clear();
        }
        match inst.op {
            DecodedOp::GetById { dst, obj, ic, .. } => {
                let fb_cold = matches!(
                    feedback.and_then(|fb| fb.ic_kind(fa.fn_id, ic)),
                    Some(IcFeedbackKind::Cold)
                );
                if !fb_cold {
                    if let Some(&cand_idx) = active.get(&obj) {
                        candidates[cand_idx].consumers.push(idx);
                    } else if dst != obj {
                        let cand_idx = candidates.len();
                        candidates.push(Candidate {
                            prod_idx: idx,
                            consumers: Vec::new(),
                        });
                        active.insert(obj, cand_idx);
                    }
                }
                // Writing `dst` overwrites that register; if `dst == obj`, `obj` is no longer cached.
                active.remove(&dst);
            }
            DecodedOp::PutById { obj, ic, .. } => {
                // Fast-path `PIC_OWN_INLINE`/`PIC_OWN_OVERFLOW` preserves every object's shape;
                // `PIC_ADD_INLINE` invalidates all other active CSE slots before updating this
                // slot's cached header to the new shape ID; `cold_pic_put_poly`/`check_slow`
                // invalidate all live slots via `active_slots_at[inst_idx]`. PGO `Cold` /
                // `MonoAddInline` sites bypass this path, so clear CSE.
                let fb_breaks_cse = matches!(
                    feedback.and_then(|fb| fb.ic_kind(fa.fn_id, ic)),
                    Some(IcFeedbackKind::Cold | IcFeedbackKind::MonoAddInline)
                );
                if fb_breaks_cse {
                    active.clear();
                } else if let Some(&cand_idx) = active.get(&obj) {
                    candidates[cand_idx].consumers.push(idx);
                } else {
                    let cand_idx = candidates.len();
                    candidates.push(Candidate {
                        prod_idx: idx,
                        consumers: Vec::new(),
                    });
                    active.insert(obj, cand_idx);
                }
            }
            // Any control-flow terminator, call, construct, or heap/shape/cell mutation clears all CSE state.
            DecodedOp::Call { .. }
            | DecodedOp::Call0 { .. }
            | DecodedOp::Call1 { .. }
            | DecodedOp::Call2 { .. }
            | DecodedOp::Call3 { .. }
            | DecodedOp::CallThis0 { .. }
            | DecodedOp::CallThis1 { .. }
            | DecodedOp::CallThis2 { .. }
            | DecodedOp::CallProp0 { .. }
            | DecodedOp::CallProp1 { .. }
            | DecodedOp::CallProp2 { .. }
            | DecodedOp::Construct { .. }
            | DecodedOp::CallBuiltin { .. }
            | DecodedOp::PutGlobalById { .. }
            | DecodedOp::PutByVal { .. }
            | DecodedOp::PutByIdx { .. }
            | DecodedOp::PutOwnBySlot { .. }
            | DecodedOp::DeleteById { .. }
            | DecodedOp::DeleteByVal { .. }
            | DecodedOp::StoreCell { .. }
            | DecodedOp::SetClosureUpval { .. }
            | DecodedOp::ArrayPush { .. }
            | DecodedOp::Jmp { .. }
            | DecodedOp::Jmp32 { .. }
            | DecodedOp::Ret(_)
            | DecodedOp::RetUndef
            | DecodedOp::Throw(_)
            | DecodedOp::ThrowError { .. }
            | DecodedOp::IterOpen { .. }
            | DecodedOp::IterNext { .. }
            | DecodedOp::IterClose { .. }
            | DecodedOp::DefineOwn { .. }
            | DecodedOp::IncAndJLessN { .. } => {
                active.clear();
            }
            _ => {
                let (_, defs) = op_use_def(inst.op, fa.meta.num_regs);
                for r in defs.iter() {
                    active.remove(&r);
                }
            }
        }
    }

    // Color candidates that have at least one consumer into reusable slots `0..max_slots`.
    // Because `active` clears at every label/terminator, intervals assigned the same slot are
    // strictly disjoint (`slot_free_at[s] < cand.prod_idx`), and each Producer resets `_cse_hdr_s = 0u`.
    let max_slots = if compact_ics {
        MAX_COMPACT_CSE_SLOTS
    } else {
        MAX_CSE_SLOTS
    };
    let mut roles = vec![None; n];
    let mut active_slots_at = vec![0u16; n];
    let mut slot_free_at = [0usize; MAX_CSE_SLOTS];
    let mut num_slots = 0usize;

    for cand in candidates {
        if cand.consumers.is_empty() {
            continue;
        }
        let last_use = *cand.consumers.last().unwrap();
        let slot = if let Some(s) = (0..num_slots).find(|&s| slot_free_at[s] < cand.prod_idx) {
            s
        } else if num_slots < max_slots {
            let s = num_slots;
            num_slots += 1;
            s
        } else {
            continue;
        };
        slot_free_at[slot] = last_use;
        let bit = 1u16 << slot;

        roles[cand.prod_idx] = Some(CseRole::Producer(slot as u8));
        for &c_idx in &cand.consumers {
            roles[c_idx] = Some(CseRole::Consumer(slot as u8));
        }
        // Any slow path strictly after `prod_idx` and up to `last_use` (exclusive of `last_use`,
        // since the last consumer does not need to invalidate itself for a later user)
        // must reset `_cse_hdr_{slot} = 0u` so getters / setters / valueOf / moving GC stay 100% sound.
        for mask in active_slots_at.iter_mut().take(last_use).skip(cand.prod_idx + 1) {
            *mask |= bit;
        }
    }

    GetByIdCsePlan {
        num_slots,
        roles,
        active_slots_at,
    }
}

/// Emit the PGO-specialized or default 2-way inline PIC probe (`PIC_OWN_INLINE`,
/// `PIC_OWN_OVERFLOW`, `PIC_ABSENT`) + outlined cold secondary helper.
/// Non-dict shapes cached in PICs (`!is_dict`, `object.rs`) never leave `SV_EMPTY` in defined
/// slots (`delete` transitions to a dict shape before writing `SV_EMPTY`), so own-slot reads
/// unpack directly without an `SV_EMPTY` check.
/// Expects `_o`, `_sh`, `_ic`, `_pic`, `_hit`, `_gv` to be in scope.
fn emit_pic_get_probe(
    out: &mut String,
    prefix: &str,
    dst: u8,
    atom: u16,
    fb_kind: Option<IcFeedbackKind>,
) {
    match fb_kind {
        Some(IcFeedbackKind::MonoOwnInline) => {
            let _ = writeln!(out, "              if (__builtin_expect(_pic->entries[0].shape_id == _sh && (_pic->entries[0].kind_epoch & 0xffu) == PIC_OWN_INLINE && _pic->entries[0].slot < _ic, 1)) {{");
            let _ = writeln!(out, "                  uint32_t _sv; memcpy(&_sv, _o + 16 + (size_t)_pic->entries[0].slot * 4u, 4); r{dst} = unpack_sv(cage, _sv); _hit = 1;");
            let _ = writeln!(out, "              }}");
        }
        Some(IcFeedbackKind::PolyOwnInline) => {
            let _ = writeln!(out, "              if (__builtin_expect(_pic->entries[0].shape_id == _sh && (_pic->entries[0].kind_epoch & 0xffu) == PIC_OWN_INLINE && _pic->entries[0].slot < _ic, 1)) {{");
            let _ = writeln!(out, "                  uint32_t _sv; memcpy(&_sv, _o + 16 + (size_t)_pic->entries[0].slot * 4u, 4); r{dst} = unpack_sv(cage, _sv); _hit = 1;");
            let _ = writeln!(out, "              }} else if (_pic->entries[1].shape_id == _sh && (_pic->entries[1].kind_epoch & 0xffu) == PIC_OWN_INLINE && _pic->entries[1].slot < _ic) {{");
            let _ = writeln!(out, "                  uint32_t _sv; memcpy(&_sv, _o + 16 + (size_t)_pic->entries[1].slot * 4u, 4); r{dst} = unpack_sv(cage, _sv); _hit = 1;");
            let _ = writeln!(out, "              }} else if (_pic->entries[2].shape_id == _sh && (_pic->entries[2].kind_epoch & 0xffu) == PIC_OWN_INLINE && _pic->entries[2].slot < _ic) {{");
            let _ = writeln!(out, "                  uint32_t _sv; memcpy(&_sv, _o + 16 + (size_t)_pic->entries[2].slot * 4u, 4); r{dst} = unpack_sv(cage, _sv); _hit = 1;");
            let _ = writeln!(out, "              }} else if (_pic->entries[3].shape_id == _sh && (_pic->entries[3].kind_epoch & 0xffu) == PIC_OWN_INLINE && _pic->entries[3].slot < _ic) {{");
            let _ = writeln!(out, "                  uint32_t _sv; memcpy(&_sv, _o + 16 + (size_t)_pic->entries[3].slot * 4u, 4); r{dst} = unpack_sv(cage, _sv); _hit = 1;");
            let _ = writeln!(out, "              }}");
        }
        Some(IcFeedbackKind::MonoProtoInline) => {
            let _ = writeln!(out, "              if (__builtin_expect(_pic->entries[0].shape_id == _sh && (_pic->entries[0].kind_epoch & 0xffu) == PIC_PROTO_INLINE && (_pic->entries[0].kind_epoch >> 8) == (vm->proto_epoch & 0x00ffffffu), 1)) {{");
            let _ = writeln!(out, "                  uint32_t _sv; memcpy(&_sv, cage + _pic->entries[0].aux_u32 + 16 + (size_t)_pic->entries[0].slot * 4u, 4); r{dst} = unpack_sv(cage, _sv); _hit = 1;");
            let _ = writeln!(out, "              }}");
        }
        Some(IcFeedbackKind::MonoOwnOverflow) => {
            let _ = writeln!(out, "              if (__builtin_expect(_pic->entries[0].shape_id == _sh && (_pic->entries[0].kind_epoch & 0xffu) == PIC_OWN_OVERFLOW && _ic == _pic->entries[0].aux_u32, 1)) {{");
            let _ = writeln!(out, "                  uint32_t _ovf; memcpy(&_ovf, _o + 8, 4); if (__builtin_expect(_ovf != 0u, 1)) {{ uint32_t _ovl; memcpy(&_ovl, cage + _ovf + 8, 4); if (__builtin_expect(_pic->entries[0].slot < _ovl, 1)) {{ uint32_t _sv; memcpy(&_sv, cage + _ovf + 16 + (size_t)_pic->entries[0].slot * 4u, 4); r{dst} = unpack_sv(cage, _sv); _hit = 1; }} }}");
            let _ = writeln!(out, "              }}");
        }
        Some(IcFeedbackKind::MonoAbsent) => {
            let _ = writeln!(out, "              if (__builtin_expect(_pic->entries[0].shape_id == _sh && (_pic->entries[0].kind_epoch & 0xffu) == PIC_ABSENT && (_pic->entries[0].kind_epoch >> 8) == (vm->proto_epoch & 0x00ffffffu), 1)) {{");
            let _ = writeln!(out, "                  r{dst} = ETAG_UNDEFINED; _hit = 1;");
            let _ = writeln!(out, "              }}");
        }
        _ => {
            let _ = writeln!(out, "              const PicEntry *_pe = NULL;");
            let _ = writeln!(out, "              if (__builtin_expect(_sh != 0u && _pic->entries[0].shape_id == _sh, 1)) {{ _pe = &_pic->entries[0]; }}");
            let _ = writeln!(out, "              else if (_sh != 0u && _pic->entries[1].shape_id == _sh) {{ _pe = &_pic->entries[1]; }}");
            let _ = writeln!(out, "              if (__builtin_expect(_pe != NULL, 1)) {{");
            let _ = writeln!(out, "                  uint32_t _ke = _pe->kind_epoch, _kd = _ke & 0xffu, _sl = _pe->slot;");
            let _ = writeln!(out, "                  if (__builtin_expect(_kd == PIC_OWN_INLINE && _sl < _ic, 1)) {{");
            let _ = writeln!(out, "                      uint32_t _sv; memcpy(&_sv, _o + 16 + (size_t)_sl * 4u, 4); r{dst} = unpack_sv(cage, _sv); _hit = 1;");
            let _ = writeln!(out, "                  }} else if (_kd == PIC_OWN_OVERFLOW && _ic == _pe->aux_u32) {{");
            let _ = writeln!(out, "                      uint32_t _ov; memcpy(&_ov, _o + 8, 4);");
            let _ = writeln!(out, "                      if (__builtin_expect(_ov != 0u, 1)) {{ uint32_t _ovl; memcpy(&_ovl, cage + _ov + 8, 4); if (__builtin_expect(_sl < _ovl, 1)) {{ uint32_t _sv; memcpy(&_sv, cage + _ov + 16 + (size_t)_sl * 4u, 4); r{dst} = unpack_sv(cage, _sv); _hit = 1; }} }}");
            let _ = writeln!(out, "                  }} else if (_kd == PIC_ABSENT && (_ke >> 8) == (vm->proto_epoch & 0x00ffffffu)) {{");
            let _ = writeln!(out, "                      r{dst} = ETAG_UNDEFINED; _hit = 1;");
            let _ = writeln!(out, "                  }}");
            let _ = writeln!(out, "              }}");
        }
    }
    let _ = writeln!(out, "              if (__builtin_expect(!_hit, 0)) {{");
    let _ = writeln!(out, "                  uint64_t _ev = ETAG_UNDEFINED; int _gk = {prefix}_cold_pic_get_extra(vm, cage, _o, _sh, _ic, {atom}u, _pic, &_ev);");
    let _ = writeln!(out, "                  if (_gk == 1) {{ r{dst} = _ev; _hit = 1; }} else if (_gk == 2) {{ _gv = _ev; _hit = 2; }}");
    let _ = writeln!(out, "              }}");
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_get_by_id(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    inst_idx: usize,
    pc: usize,
    len: usize,
    dst: u8,
    obj: u8,
    atom: u16,
    ic: u8,
    live_after: RegSet,
) {
    let prefix = ctx.prefix;
    let post_pc = pc + len;
    let fb_kind = ctx.feedback.and_then(|fb| fb.ic_kind(ctx.fa.fn_id, ic));
    let is_cold = matches!(fb_kind, Some(IcFeedbackKind::Cold));
    if ctx.compact_ics || is_cold {
        let role = if is_cold { None } else { ctx.cse.roles[inst_idx] };
        let emit_compact_get_probe = |out: &mut String, two_way: bool| {
            if two_way {
                let _ = writeln!(out, "          const Pic4 *_p = &ics[{ic}u]; const PicEntry *_pe = (_p->entries[0].shape_id == _sh) ? &_p->entries[0] : ((_p->entries[1].shape_id == _sh) ? &_p->entries[1] : NULL); if (__builtin_expect(_pe != NULL, 1)) {{ uint32_t _ke = _pe->kind_epoch, _kd = _ke & 0xffu, _sl = _pe->slot; if (__builtin_expect(_kd == PIC_OWN_INLINE && _sl < _ic, 1)) {{ uint32_t _sv; memcpy(&_sv, _o + 16u + (size_t)_sl * 4u, 4); _cr = unpack_sv(cage, _sv); _gk = 1; }} else if (_kd == PIC_OWN_OVERFLOW && _ic == _pe->aux_u32) {{ uint32_t _ov; memcpy(&_ov, _o + 8, 4); if (__builtin_expect(_ov != 0u, 1)) {{ uint32_t _ovl; memcpy(&_ovl, cage + _ov + 8, 4); if (__builtin_expect(_sl < _ovl, 1)) {{ uint32_t _sv; memcpy(&_sv, cage + _ov + 16u + (size_t)_sl * 4u, 4); _cr = unpack_sv(cage, _sv); _gk = 1; }} }} }} else if (_kd == PIC_ABSENT && (_ke >> 8) == (vm->proto_epoch & 0x00ffffffu)) {{ _cr = ETAG_UNDEFINED; _gk = 1; }} }}");
            } else {
                let _ = writeln!(out, "          if (__builtin_expect(ics[{ic}u].entries[0].shape_id == _sh, 1)) {{ uint32_t _kd = ics[{ic}u].entries[0].kind_epoch & 0xffu, _sl = ics[{ic}u].entries[0].slot; if (__builtin_expect(_kd == PIC_OWN_INLINE && _sl < _ic, 1)) {{ uint32_t _sv; memcpy(&_sv, _o + 16u + (size_t)_sl * 4u, 4); _cr = unpack_sv(cage, _sv); _gk = 1; }} else if (_kd == PIC_OWN_OVERFLOW && _ic == ics[{ic}u].entries[0].aux_u32) {{ uint32_t _ov; memcpy(&_ov, _o + 8, 4); if (__builtin_expect(_ov != 0u, 1)) {{ uint32_t _ovl; memcpy(&_ovl, cage + _ov + 8, 4); if (__builtin_expect(_sl < _ovl, 1)) {{ uint32_t _sv; memcpy(&_sv, cage + _ov + 16u + (size_t)_sl * 4u, 4); _cr = unpack_sv(cage, _sv); _gk = 1; }} }} }} }}");
            }
        };
        // @ref LLP 0007.006#1-aot-inline-leaf-calls-monomorphic-getbyid-and-ctz-dead-register-clearing — inline monomorphic GetById entries[0] probe
        if ctx.compact_ics && !is_cold {
            let two_way = !ctx.use_ool_helpers;
            let _ = writeln!(out, "    {{ uint64_t _cr = ETAG_UNDEFINED; int _gk = 0;");
            match role {
                Some(CseRole::Consumer(slot)) => {
                    let _ = writeln!(out, "      if (__builtin_expect(_cse_hdr_{slot} != 0u, 1)) {{ const uint8_t *_o = _cse_o_{slot}; uint32_t _sh = (uint32_t)(_cse_hdr_{slot} >> 32), _ic = ((uint32_t)_cse_hdr_{slot}) >> 16;");
                    emit_compact_get_probe(out, two_way);
                    let _ = writeln!(out, "      }}");
                }
                Some(CseRole::Producer(slot)) => {
                    let _ = writeln!(out, "      _cse_hdr_{slot} = 0u;");
                    let _ = writeln!(out, "      if (__builtin_expect((r{obj} & PTAG_MASK) == PTAG_OBJECT, 1)) {{ uint8_t *_o = cage + (uint32_t)r{obj}; uint64_t _hdr; memcpy(&_hdr, _o, 8); uint32_t _sh = (uint32_t)(_hdr >> 32), _ic = ((uint32_t)_hdr >> 16) & 0xffffu; if (__builtin_expect(((uint32_t)_hdr & 0xffu) == CELL_OBJECT && _sh != 0u, 1)) {{");
                    emit_compact_get_probe(out, two_way);
                    let _ = writeln!(out, "          if (__builtin_expect(_gk == 1, 1)) {{ _cse_o_{slot} = _o; _cse_hdr_{slot} = _hdr; }}");
                    let _ = writeln!(out, "      }} }}");
                }
                None => {
                    let _ = writeln!(out, "      if (__builtin_expect((r{obj} & PTAG_MASK) == PTAG_OBJECT, 1)) {{ const uint8_t *_o = cage + (uint32_t)r{obj}; uint64_t _hdr; memcpy(&_hdr, _o, 8); uint32_t _sh = (uint32_t)(_hdr >> 32), _ic = ((uint32_t)_hdr >> 16) & 0xffffu; if (__builtin_expect(((uint32_t)_hdr & 0xffu) == CELL_OBJECT && _sh != 0u, 1)) {{");
                    emit_compact_get_probe(out, two_way);
                    let _ = writeln!(out, "      }} }}");
                }
            }
            let _ = writeln!(out, "      if (__builtin_expect(!_gk, 0)) {{ _gk = {prefix}_compact_get_by_id(vm, cage, r{obj}, {atom}u, &ics[{ic}u], &_cr); }}");
        } else {
            let _ = writeln!(out, "    {{ uint64_t _cr = ETAG_UNDEFINED; int _gk = {prefix}_compact_get_by_id(vm, cage, r{obj}, {atom}u, &ics[{ic}u], &_cr);");
        }
        let _ = write!(out, "      if (__builtin_expect(_gk != 1, 0)) {{ ");
        ctx.spill(out, live_after, pc);
        let _ = writeln!(out, " int32_t _cst = {prefix}_compact_get_id_slow(vm, fp, fm, {pc}u, {post_pc}u, r{obj}, {atom}u, &ics[{ic}u], {dst}u, _gk, &_cr);");
        let _ = writeln!(out, "          if (__builtin_expect(_cst == DISPATCH_BUDGET, 0)) return DISPATCH_BUDGET;");
        let _ = writeln!(out, "          RELOAD_BUDGET(); if (__builtin_expect(_cst != DISPATCH_OK, 0)) {{ if (_cst == DISPATCH_THROW) {{ AOT_THROW_AT({pc}u); }} SAVE_BUDGET(); return _cst; }}");
        let _ = write!(out, "          ");
        ctx.reload(out, live_after);
        crate::dataview_opt::emit_dv_invalidate(out, &ctx.dv_plan, inst_idx);
        crate::num_opt::emit_glicm_invalidate(out, &ctx.glicm_plan, inst_idx);
        crate::ta_opt::emit_ta_invalidate(out, &ctx.ta_plan, inst_idx);
        emit_cse_inv(out, ctx.cse.active_slots_at[inst_idx], " ");
        let _ = writeln!(out, " }} r{dst} = _cr; }}");
        return;
    }

    let role = ctx.cse.roles[inst_idx];
    let _ = writeln!(out, "    {{ int _hit = 0; uint64_t _gv = ETAG_UNDEFINED;");
    match role {
        Some(CseRole::Producer(slot)) => {
            let _ = writeln!(out, "      _cse_hdr_{slot} = 0u;");
            let _ = writeln!(out, "      if (__builtin_expect((r{obj} & PTAG_MASK) == PTAG_OBJECT, 1)) {{");
            let _ = writeln!(out, "          uint8_t *_o = cage + (uint32_t)r{obj}; uint64_t _hdr; memcpy(&_hdr, _o, 8);");
            let _ = writeln!(out, "          uint32_t _kind = (uint32_t)_hdr & 0xffu;");
            let _ = writeln!(out, "          if (__builtin_expect(_kind == CELL_OBJECT, 1)) {{");
            let _ = writeln!(out, "              uint32_t _sh = (uint32_t)(_hdr >> 32), _ic = ((uint32_t)_hdr) >> 16;");
            let _ = writeln!(out, "              Pic4 *_pic = &ics[{ic}u];");
            emit_pic_get_probe(out, prefix, dst, atom, fb_kind);
            let _ = writeln!(out, "              if (__builtin_expect(_hit == 1, 1)) {{ _cse_o_{slot} = _o; _cse_hdr_{slot} = _hdr; }}");
            let _ = writeln!(out, "          }} else {{");
            let _ = writeln!(out, "              uint64_t _sv_out = ETAG_UNDEFINED;");
            let _ = writeln!(out, "              if ({prefix}_pic_get_synth_cell(vm, cage, _o, _hdr, &ics[{ic}u], &_sv_out)) {{ r{dst} = _sv_out; _hit = 1; }}");
            let _ = writeln!(out, "          }}");
            let _ = writeln!(out, "      }} else if ((r{obj} & PTAG_MASK) == PTAG_STRING) {{");
            let _ = writeln!(out, "          uint64_t _sv_out = ETAG_UNDEFINED;");
            let _ = writeln!(out, "          if (inline_pic_get_proto_synth(vm, cage, SYNTH_SHAPE_STRING, &ics[{ic}u], &_sv_out)) {{ r{dst} = _sv_out; _hit = 1; }}");
            let _ = writeln!(out, "      }}");
        }
        Some(CseRole::Consumer(slot)) => {
            let _ = writeln!(out, "      if (__builtin_expect(_cse_hdr_{slot} != 0u, 1)) {{");
            let _ = writeln!(out, "          uint8_t *_o = _cse_o_{slot}; uint32_t _sh = (uint32_t)(_cse_hdr_{slot} >> 32), _ic = ((uint32_t)_cse_hdr_{slot}) >> 16;");
            let _ = writeln!(out, "          Pic4 *_pic = &ics[{ic}u];");
            emit_pic_get_probe(out, prefix, dst, atom, fb_kind);
            let _ = writeln!(out, "      }} else {{");
            let _ = writeln!(out, "          uint64_t _ev = ETAG_UNDEFINED; int _gk = {prefix}_compact_get_by_id(vm, cage, r{obj}, {atom}u, &ics[{ic}u], &_ev);");
            let _ = writeln!(out, "          if (_gk == 1) {{ r{dst} = _ev; _hit = 1; }} else if (_gk == 2) {{ _gv = _ev; _hit = 2; }}");
            let _ = writeln!(out, "      }}");
        }
        None => {
            let _ = writeln!(out, "      if (__builtin_expect((r{obj} & PTAG_MASK) == PTAG_OBJECT, 1)) {{");
            let _ = writeln!(out, "          uint8_t *_o = cage + (uint32_t)r{obj}; uint64_t _hdr; memcpy(&_hdr, _o, 8);");
            let _ = writeln!(out, "          uint32_t _kind = (uint32_t)_hdr & 0xffu;");
            let _ = writeln!(out, "          if (__builtin_expect(_kind == CELL_OBJECT, 1)) {{");
            let _ = writeln!(out, "              uint32_t _sh = (uint32_t)(_hdr >> 32), _ic = ((uint32_t)_hdr) >> 16;");
            let _ = writeln!(out, "              Pic4 *_pic = &ics[{ic}u];");
            emit_pic_get_probe(out, prefix, dst, atom, fb_kind);
            let _ = writeln!(out, "          }} else {{");
            let _ = writeln!(out, "              uint64_t _sv_out = ETAG_UNDEFINED;");
            let _ = writeln!(out, "              if ({prefix}_pic_get_synth_cell(vm, cage, _o, _hdr, &ics[{ic}u], &_sv_out)) {{ r{dst} = _sv_out; _hit = 1; }}");
            let _ = writeln!(out, "          }}");
            let _ = writeln!(out, "      }} else if ((r{obj} & PTAG_MASK) == PTAG_STRING) {{");
            let _ = writeln!(out, "          uint64_t _sv_out = ETAG_UNDEFINED;");
            let _ = writeln!(out, "          if (inline_pic_get_proto_synth(vm, cage, SYNTH_SHAPE_STRING, &ics[{ic}u], &_sv_out)) {{ r{dst} = _sv_out; _hit = 1; }}");
            let _ = writeln!(out, "      }}");
        }
    }
    let _ = write!(out, "      if (__builtin_expect(_hit != 1, 0)) {{ uint64_t _gr = _gv; ");
    ctx.spill(out, live_after, pc);
    let _ = writeln!(out, " int32_t _cst = {prefix}_compact_get_id_slow(vm, fp, fm, {pc}u, {post_pc}u, r{obj}, {atom}u, &ics[{ic}u], {dst}u, _hit, &_gr);");
    let _ = writeln!(out, "          if (__builtin_expect(_cst == DISPATCH_BUDGET, 0)) return DISPATCH_BUDGET;");
    let _ = writeln!(out, "          RELOAD_BUDGET(); if (__builtin_expect(_cst != DISPATCH_OK, 0)) {{ if (_cst == DISPATCH_THROW) {{ AOT_THROW_AT({pc}u); }} SAVE_BUDGET(); return _cst; }}");
    let _ = write!(out, "          ");
    ctx.reload(out, live_after);
    crate::dataview_opt::emit_dv_invalidate(out, &ctx.dv_plan, inst_idx);
    crate::num_opt::emit_glicm_invalidate(out, &ctx.glicm_plan, inst_idx);
    crate::ta_opt::emit_ta_invalidate(out, &ctx.ta_plan, inst_idx);
    emit_cse_inv(out, ctx.cse.active_slots_at[inst_idx], " ");
    let _ = writeln!(out, " r{dst} = _gr; }} }}");
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_put_by_id(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    inst_idx: usize,
    pc: usize,
    obj: u8,
    val: u8,
    atom: u16,
    ic: u8,
    live_after: RegSet,
) {
    let fb_kind = ctx.feedback.and_then(|fb| fb.ic_kind(ctx.fa.fn_id, ic));
    let is_cold = matches!(fb_kind, Some(IcFeedbackKind::Cold));
    if ctx.compact_ics || is_cold {
        let prefix = ctx.prefix;
        let inv_mask = ctx.cse.active_slots_at[inst_idx];
        if ctx.compact_ics && !is_cold && (!ctx.use_ool_helpers || !ctx.large_unselected) {
            let two_way = !ctx.use_ool_helpers;
            let role = ctx.cse.roles[inst_idx];
            let emit_compact_put_probe = |out: &mut String, cse_slot: Option<u8>, is_consumer: bool| {
                let hdr_lo = if is_consumer {
                    format!("(uint32_t)_cse_hdr_{}", cse_slot.unwrap())
                } else {
                    "(uint32_t)_hdr".to_owned()
                };
                if two_way {
                    let _ = write!(out, "          const Pic4 *_p = &ics[{ic}u]; const PicEntry *_pe = (_p->entries[0].shape_id == _sh) ? &_p->entries[0] : ((_p->entries[1].shape_id == _sh) ? &_p->entries[1] : NULL); if (__builtin_expect(_pe != NULL, 1)) {{");
                } else {
                    let _ = write!(out, "          const PicEntry *_pe = &ics[{ic}u].entries[0]; if (__builtin_expect(_pe->shape_id == _sh, 1)) {{");
                }
                let _ = write!(out, " uint32_t _ke = _pe->kind_epoch, _kd = _ke & 0xffu, _sl = _pe->slot, _sv; if (__builtin_expect(_kd == PIC_OWN_INLINE && _sl < _ic, 1)) {{ if (__builtin_expect(try_pack_sv_fast(vm, cage, r{val}, &_sv), 1)) {{ memcpy(_o + 16u + (size_t)_sl * 4u, &_sv, 4); check_write_barrier(vm, cage, _off, _sv); _ph = 1;");
                if !is_consumer && let Some(s) = cse_slot {
                    let _ = write!(out, " _cse_o_{s} = _o; _cse_hdr_{s} = _hdr;");
                }
                let _ = write!(out, " }} }} else if (_kd == PIC_ADD_INLINE && (_ke >> 8) == (vm->proto_epoch & 0x00ffffffu) && _sl < _ic) {{ if (__builtin_expect(try_pack_sv_fast(vm, cage, r{val}, &_sv), 1)) {{ uint32_t _nsh = _pe->aux_u32;");
                if cse_slot.is_some() {
                    let _ = write!(out, " uint64_t _nhdr = ((uint64_t)_nsh << 32) | (uint64_t){hdr_lo};");
                }
                let _ = write!(out, " memcpy(_o + 16u + (size_t)_sl * 4u, &_sv, 4); memcpy(_o + 4u, &_nsh, 4); check_write_barrier(vm, cage, _off, _sv); _ph = 1;");
                emit_cse_inv(out, inv_mask, " ");
                if let Some(s) = cse_slot {
                    let _ = write!(out, " _cse_o_{s} = _o; _cse_hdr_{s} = _nhdr;");
                }
                let _ = write!(out, " }} }} else if (_kd == PIC_OWN_OVERFLOW && _ic == _pe->aux_u32) {{ uint32_t _ovf; memcpy(&_ovf, _o + 8, 4); if (__builtin_expect(_ovf != 0u, 1)) {{ uint32_t _ovl; memcpy(&_ovl, cage + _ovf + 8, 4); if (__builtin_expect(_sl < _ovl && try_pack_sv_fast(vm, cage, r{val}, &_sv), 1)) {{ memcpy(cage + _ovf + 16u + (size_t)_sl * 4u, &_sv, 4); check_write_barrier(vm, cage, _ovf, _sv); _ph = 1;");
                if !is_consumer && let Some(s) = cse_slot {
                    let _ = write!(out, " _cse_o_{s} = _o; _cse_hdr_{s} = _hdr;");
                }
                let _ = writeln!(out, " }} }} }} }}");
            };
            let _ = writeln!(out, "    {{ int _ph = 0;");
            match role {
                Some(CseRole::Consumer(slot)) => {
                    let _ = writeln!(out, "      if (__builtin_expect(_cse_hdr_{slot} != 0u, 1)) {{ uint8_t *_o = _cse_o_{slot}; uint32_t _off = (uint32_t)(_o - cage); uint32_t _sh = (uint32_t)(_cse_hdr_{slot} >> 32), _ic = ((uint32_t)_cse_hdr_{slot}) >> 16;");
                    emit_compact_put_probe(out, Some(slot), true);
                    let _ = writeln!(out, "      }}");
                }
                Some(CseRole::Producer(slot)) => {
                    let _ = writeln!(out, "      _cse_hdr_{slot} = 0u;");
                    let _ = writeln!(out, "      if (__builtin_expect((r{obj} & PTAG_MASK) == PTAG_OBJECT, 1)) {{ uint32_t _off = (uint32_t)r{obj}; uint8_t *_o = cage + _off; uint64_t _hdr; memcpy(&_hdr, _o, 8); uint32_t _sh = (uint32_t)(_hdr >> 32), _ic = ((uint32_t)_hdr >> 16) & 0xffffu; if (__builtin_expect(((uint32_t)_hdr & 0xffu) == CELL_OBJECT && _sh != 0u, 1)) {{");
                    emit_compact_put_probe(out, Some(slot), false);
                    let _ = writeln!(out, "      }} }}");
                }
                None => {
                    let _ = writeln!(out, "      if (__builtin_expect((r{obj} & PTAG_MASK) == PTAG_OBJECT, 1)) {{ uint32_t _off = (uint32_t)r{obj}; uint8_t *_o = cage + _off; uint64_t _hdr; memcpy(&_hdr, _o, 8); uint32_t _sh = (uint32_t)(_hdr >> 32), _ic = ((uint32_t)_hdr >> 16) & 0xffffu; if (__builtin_expect(((uint32_t)_hdr & 0xffu) == CELL_OBJECT && _sh != 0u, 1)) {{");
                    emit_compact_put_probe(out, None, false);
                    let _ = writeln!(out, "      }} }}");
                }
            }
            let _ = write!(out, "      if (__builtin_expect(!_ph, 0)) {{");
            emit_cse_inv(out, inv_mask, " ");
            let _ = write!(out, " if (__builtin_expect(!{prefix}_compact_put_by_id(vm, cage, r{obj}, r{val}, {atom}u, &ics[{ic}u]), 0)) {{ ");
            ctx.spill(out, live_after, pc);
            let _ = write!(out, " (void)ibex_slow_put_by_id(vm, r{obj}, r{val}, {atom}u, &ics[{ic}u]); ");
            ctx.check_slow(out, inst_idx, pc, live_after);
            let _ = writeln!(out, " }} }} }}");
        } else {
            let _ = write!(out, "    {{");
            emit_cse_inv(out, inv_mask, " ");
            let _ = write!(out, " if (__builtin_expect(!{prefix}_compact_put_by_id(vm, cage, r{obj}, r{val}, {atom}u, &ics[{ic}u]), 0)) {{ ");
            ctx.spill(out, live_after, pc);
            let _ = write!(out, " (void)ibex_slow_put_by_id(vm, r{obj}, r{val}, {atom}u, &ics[{ic}u]); ");
            ctx.check_slow(out, inst_idx, pc, live_after);
            let _ = writeln!(out, " }} }}");
        }
        return;
    }
    let prefix = ctx.prefix;
    if matches!(fb_kind, Some(IcFeedbackKind::MonoAddInline)) {
        let _ = writeln!(out, "    {{ int _hit = 0;");
        let _ = writeln!(out, "      if (__builtin_expect((r{obj} & PTAG_MASK) == PTAG_OBJECT, 1)) {{");
        let _ = writeln!(out, "          uint32_t _off = (uint32_t)r{obj}; uint8_t *_o = cage + _off; uint64_t _hdr; memcpy(&_hdr, _o, 8); uint32_t _m = (uint32_t)_hdr;");
        let _ = writeln!(out, "          if (__builtin_expect((_m & 0xffu) == CELL_OBJECT, 1)) {{");
        let _ = writeln!(out, "              uint32_t _sh = (uint32_t)(_hdr >> 32), _ic = _m >> 16; Pic4 *_pic = &ics[{ic}u];");
        let _ = writeln!(out, "              if (__builtin_expect(_sh != 0u && _pic->entries[0].shape_id == _sh && (_pic->entries[0].kind_epoch & 0xffu) == PIC_ADD_INLINE && (_pic->entries[0].kind_epoch >> 8) == (vm->proto_epoch & 0x00ffffffu) && _pic->entries[0].slot < _ic, 1)) {{");
        let _ = writeln!(out, "                  uint32_t _sv;");
        let _ = writeln!(out, "                  if (__builtin_expect(try_pack_sv_fast(vm, cage, r{val}, &_sv), 1)) {{");
        let _ = writeln!(out, "                      uint32_t _nsh = _pic->entries[0].aux_u32; memcpy(_o + 16 + (size_t)_pic->entries[0].slot * 4u, &_sv, 4); memcpy(_o + 4, &_nsh, 4); check_write_barrier(vm, cage, _off, _sv); _hit = 1;");
        let _ = writeln!(out, "                  }}");
        let _ = writeln!(out, "              }}");
        let _ = writeln!(out, "              if (__builtin_expect(!_hit, 0)) {{");
        let _ = writeln!(out, "                  _hit = {prefix}_cold_pic_put_poly(vm, cage, _off, _sh, _ic, {atom}u, _pic, r{val});");
        let _ = writeln!(out, "              }}");
        let _ = writeln!(out, "          }} else if ((_m & 0xffu) == CELL_ARRAY) {{");
        let _ = writeln!(out, "              _hit = {prefix}_try_put_arr_len(cage, _o, _hdr, &ics[{ic}u], r{val});");
        let _ = writeln!(out, "          }}");
        let _ = writeln!(out, "      }}");
        let _ = write!(out, "      if (__builtin_expect(!_hit, 0)) {{ ");
        ctx.spill(out, live_after, pc);
        let _ = write!(out, " (void)ibex_slow_put_by_id(vm, r{obj}, r{val}, {atom}u, &ics[{ic}u]); ");
        ctx.check_slow(out, inst_idx, pc, live_after);
        let _ = writeln!(out, " }} }}");
        return;
    }
    let role = ctx.cse.roles[inst_idx];
    let inv_mask = ctx.cse.active_slots_at[inst_idx];
    let emit_invalidate_active = |out: &mut String, indent: &str| {
        if inv_mask != 0 {
            emit_cse_inv(out, inv_mask, indent);
            out.push('\n');
        }
    };
    let emit_put_probe = |out: &mut String, cse_slot: Option<u8>, is_consumer: bool| {
        let hdr_lo = if is_consumer {
            format!("((uint64_t)(uint32_t)_cse_hdr_{})", cse_slot.unwrap())
        } else {
            "(_hdr & UINT64_C(0xffffffff))".to_owned()
        };
        let _ = writeln!(out, "              Pic4 *_pic = &ics[{ic}u];");
        let _ = writeln!(out, "              const PicEntry *_pe = (_sh != 0u && _pic->entries[0].shape_id == _sh) ? &_pic->entries[0] : ((_sh != 0u && _pic->entries[1].shape_id == _sh) ? &_pic->entries[1] : NULL);");
        let _ = writeln!(out, "              if (__builtin_expect(_pe != NULL, 1)) {{");
        let _ = writeln!(out, "                  uint32_t _ke = _pe->kind_epoch, _kd = _ke & 0xffu, _sl = _pe->slot, _sv;");
        let _ = writeln!(out, "                  if (__builtin_expect(_kd == PIC_OWN_INLINE && _sl < _ic, 1)) {{");
        let _ = write!(out, "                      if (__builtin_expect(try_pack_sv_fast(vm, cage, r{val}, &_sv), 1)) {{ memcpy(_o + 16 + (size_t)_sl * 4u, &_sv, 4); check_write_barrier(vm, cage, _off, _sv); _hit = 1;");
        if !is_consumer && let Some(slot) = cse_slot {
            let _ = write!(out, " _cse_o_{slot} = _o; _cse_hdr_{slot} = _hdr;");
        }
        let _ = writeln!(out, " }}");
        let _ = writeln!(out, "                  }} else if (_kd == PIC_ADD_INLINE && (_ke >> 8) == (vm->proto_epoch & 0x00ffffffu) && _sl < _ic) {{");
        let _ = write!(out, "                      if (__builtin_expect(try_pack_sv_fast(vm, cage, r{val}, &_sv), 1)) {{ uint32_t _nsh = _pe->aux_u32;");
        if cse_slot.is_some() {
            let _ = write!(out, " uint64_t _nhdr = ((uint64_t)_nsh << 32) | {hdr_lo};");
        }
        let _ = write!(out, " memcpy(_o + 16 + (size_t)_sl * 4u, &_sv, 4); memcpy(_o + 4, &_nsh, 4); check_write_barrier(vm, cage, _off, _sv); _hit = 1;");
        emit_cse_inv(out, inv_mask, " ");
        if let Some(slot) = cse_slot {
            let _ = write!(out, " _cse_o_{slot} = _o; _cse_hdr_{slot} = _nhdr;");
        }
        let _ = writeln!(out, " }}");
        let _ = writeln!(out, "                  }} else if (_kd == PIC_OWN_OVERFLOW && _ic == _pe->aux_u32) {{");
        let _ = writeln!(out, "                      uint32_t _ovf; memcpy(&_ovf, _o + 8, 4);");
        let _ = write!(out, "                      if (__builtin_expect(_ovf != 0u, 1)) {{ uint32_t _ovl; memcpy(&_ovl, cage + _ovf + 8, 4); if (__builtin_expect(_sl < _ovl && try_pack_sv_fast(vm, cage, r{val}, &_sv), 1)) {{ memcpy(cage + _ovf + 16 + (size_t)_sl * 4u, &_sv, 4); check_write_barrier(vm, cage, _ovf, _sv); _hit = 1;");
        if !is_consumer && let Some(slot) = cse_slot {
            let _ = write!(out, " _cse_o_{slot} = _o; _cse_hdr_{slot} = _hdr;");
        }
        let _ = writeln!(out, " }} }}");
        let _ = writeln!(out, "                  }}");
        let _ = writeln!(out, "              }}");
        let _ = writeln!(out, "              if (__builtin_expect(!_hit, 0)) {{");
        emit_invalidate_active(out, "                  ");
        let _ = writeln!(out, "                  _hit = {prefix}_cold_pic_put_poly(vm, cage, _off, _sh, _ic, {atom}u, _pic, r{val});");
        let _ = writeln!(out, "              }}");
    };
    let _ = writeln!(out, "    {{ int _hit = 0;");
    if let Some(CseRole::Consumer(slot)) = role {
        let _ = writeln!(out, "      if (__builtin_expect(_cse_hdr_{slot} != 0u, 1)) {{");
        let _ = writeln!(out, "          uint32_t _off = (uint32_t)r{obj}; uint8_t *_o = _cse_o_{slot}; uint32_t _sh = (uint32_t)(_cse_hdr_{slot} >> 32), _ic = ((uint32_t)_cse_hdr_{slot}) >> 16;");
        emit_put_probe(out, Some(slot), true);
        let _ = writeln!(out, "      }} else {{");
        emit_invalidate_active(out, "          ");
        let _ = writeln!(out, "          _hit = {prefix}_compact_put_by_id(vm, cage, r{obj}, r{val}, {atom}u, &ics[{ic}u]);");
        let _ = writeln!(out, "      }}");
    } else {
        let prod_slot = match role {
            Some(CseRole::Producer(slot)) => {
                let _ = writeln!(out, "      _cse_hdr_{slot} = 0u;");
                Some(slot)
            }
            _ => None,
        };
        let _ = writeln!(out, "      if (__builtin_expect((r{obj} & PTAG_MASK) == PTAG_OBJECT, 1)) {{");
        let _ = writeln!(out, "          uint32_t _off = (uint32_t)r{obj}; uint8_t *_o = cage + _off; uint64_t _hdr; memcpy(&_hdr, _o, 8); uint32_t _m = (uint32_t)_hdr;");
        let _ = writeln!(out, "          if (__builtin_expect((_m & 0xffu) == CELL_OBJECT, 1)) {{");
        let _ = writeln!(out, "              uint32_t _sh = (uint32_t)(_hdr >> 32), _ic = _m >> 16;");
        emit_put_probe(out, prod_slot, false);
        let _ = writeln!(out, "          }} else if ((_m & 0xffu) == CELL_ARRAY) {{");
        let _ = writeln!(out, "              _hit = {prefix}_try_put_arr_len(cage, _o, _hdr, &ics[{ic}u], r{val});");
        let _ = writeln!(out, "          }}");
        let _ = writeln!(out, "      }}");
    }
    let _ = write!(out, "      if (__builtin_expect(!_hit, 0)) {{ ");
    ctx.spill(out, live_after, pc);
    let _ = write!(out, " (void)ibex_slow_put_by_id(vm, r{obj}, r{val}, {atom}u, &ics[{ic}u]); ");
    ctx.check_slow(out, inst_idx, pc, live_after);
    let _ = writeln!(out, " }} }}");
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_get_global_by_id(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    inst_idx: usize,
    pc: usize,
    dst: u8,
    atom: u16,
    ic: u8,
    live_after: RegSet,
) {
    // @ref LLP 0007.005#1-inline-getglobalbyid-cap_fast_f64_val_14-and-top-level-math-unary-fast-path — inline monomorphic GetGlobalById even under compact_ics
    // @ref LLP 0007.007#1-aot-known-number-propagation--loop-invariant-getglobalbyid-hoisting — loop-invariant GetGlobalById register cache
    if let Some((lid, slot)) = ctx.glicm_plan.sites[inst_idx] {
        let mask = 1u32 << slot;
        let _ = writeln!(out, "    if (__builtin_expect((_glicm_ok_{lid} & {mask}u) != 0u, 1)) {{ r{dst} = _glicm_v_{lid}_{slot}; }} else {{");
    }
    let prefix = ctx.prefix;
    let _ = writeln!(out, "    {{ int _hit = 0; uint32_t _go = vm->global_obj; uint8_t *_g = cage + _go;");
    let _ = writeln!(out, "      uint64_t _ghdr; memcpy(&_ghdr, _g, 8); uint32_t _sh = (uint32_t)(_ghdr >> 32), _gic = ((uint32_t)_ghdr) >> 16; Pic4 *_pic = &ics[{ic}u];");
    let _ = writeln!(out, "      if (__builtin_expect(_pic->entries[0].shape_id == _sh, 1)) {{");
    let _ = writeln!(out, "          uint32_t _kd = _pic->entries[0].kind_epoch & 0xffu, _sl = _pic->entries[0].slot;");
    let _ = writeln!(out, "          if (__builtin_expect(_kd == PIC_OWN_INLINE && _sl < _gic, 1)) {{ uint32_t _sv; memcpy(&_sv, _g + 16 + (size_t)_sl * 4u, 4); r{dst} = unpack_sv(cage, _sv); _hit = 1; }}");
    let _ = writeln!(out, "          else if (_kd == PIC_OWN_OVERFLOW) {{ uint32_t _ov; memcpy(&_ov, _g + 8, 4); if (_ov != 0u) {{ uint32_t _ovl; memcpy(&_ovl, cage + _ov + 8, 4); if (_sl < _ovl) {{ uint32_t _sv; memcpy(&_sv, cage + _ov + 16 + (size_t)_sl * 4u, 4); r{dst} = unpack_sv(cage, _sv); _hit = 1; }} }} }}");
    let _ = writeln!(out, "      }} else if (__builtin_expect(_pic->entries[3].shape_id != 0u, 0)) {{");
    let _ = writeln!(out, "          uint64_t _mv; if ({prefix}_try_mega_get(vm, cage, _g, _sh, _gic, {atom}u, &_mv) == 1) {{ r{dst} = _mv; _hit = 1; }}");
    let _ = writeln!(out, "      }}");
    if let Some((lid, slot)) = ctx.glicm_plan.sites[inst_idx] {
        let mask = 1u32 << slot;
        let _ = writeln!(out, "      if (__builtin_expect(_hit, 1)) {{ _glicm_v_{lid}_{slot} = r{dst}; _glicm_ok_{lid} |= {mask}u; }} else {{");
        ctx.spill(out, live_after, pc);
        let _ = write!(out, " _pic->entries[0].shape_id = 0u; uint64_t _r = ibex_slow_get_global_by_id(vm, PTAG_OBJECT | (uint64_t)vm->global_obj, {atom}u, _pic); ");
        ctx.check_slow(out, inst_idx, pc, live_after);
        let _ = writeln!(out, " r{dst} = _r; }} }} }}");
    } else {
        let _ = write!(out, "      if (__builtin_expect(!_hit, 0)) {{ ");
        ctx.spill(out, live_after, pc);
        let _ = write!(out, " _pic->entries[0].shape_id = 0u; uint64_t _r = ibex_slow_get_global_by_id(vm, PTAG_OBJECT | (uint64_t)vm->global_obj, {atom}u, _pic); ");
        ctx.check_slow(out, inst_idx, pc, live_after);
        let _ = writeln!(out, " r{dst} = _r; }} }}");
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_put_global_by_id(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    inst_idx: usize,
    pc: usize,
    val: u8,
    atom: u16,
    ic: u8,
    live_after: RegSet,
) {
    if ctx.compact_ics {
        let prefix = ctx.prefix;
        let _ = write!(out, "    {{ if (__builtin_expect(!{prefix}_compact_put_by_id(vm, cage, PTAG_OBJECT | (uint64_t)vm->global_obj, r{val}, {atom}u, &ics[{ic}u]), 0)) {{ ");
        ctx.spill(out, live_after, pc);
        let _ = write!(out, " (void)ibex_slow_put_by_id(vm, PTAG_OBJECT | (uint64_t)vm->global_obj, r{val}, {atom}u, &ics[{ic}u]); ");
        ctx.check_slow(out, inst_idx, pc, live_after);
        let _ = writeln!(out, " }} }}");
        return;
    }
    let _ = writeln!(out, "    {{ int _hit = 0; uint32_t _go = vm->global_obj; uint8_t *_g = cage + _go;");
    let _ = writeln!(out, "      uint64_t _ghdr; memcpy(&_ghdr, _g, 8); uint32_t _sh = (uint32_t)(_ghdr >> 32), _gic = ((uint32_t)_ghdr) >> 16; Pic4 *_pic = &ics[{ic}u];");
    let _ = writeln!(out, "      if (__builtin_expect(_pic->entries[0].shape_id == _sh, 1)) {{");
    let _ = writeln!(out, "          uint32_t _kd = _pic->entries[0].kind_epoch & 0xffu, _sl = _pic->entries[0].slot, _sv;");
    let _ = writeln!(out, "          if (__builtin_expect(_kd == PIC_OWN_INLINE && _sl < _gic, 1)) {{");
    let _ = writeln!(out, "              if (__builtin_expect(try_pack_sv_fast(vm, cage, r{val}, &_sv), 1)) {{ memcpy(_g + 16 + (size_t)_sl * 4u, &_sv, 4); check_write_barrier(vm, cage, _go, _sv); _hit = 1; }}");
    let _ = writeln!(out, "          }} else if (_kd == PIC_OWN_OVERFLOW) {{");
    let _ = writeln!(out, "              uint32_t _ov; memcpy(&_ov, _g + 8, 4); if (_ov != 0u) {{ uint32_t _ovl; memcpy(&_ovl, cage + _ov + 8, 4); if (_sl < _ovl && __builtin_expect(try_pack_sv_fast(vm, cage, r{val}, &_sv), 1)) {{ memcpy(cage + _ov + 16 + (size_t)_sl * 4u, &_sv, 4); check_write_barrier(vm, cage, _ov, _sv); _hit = 1; }} }}");
    let _ = writeln!(out, "          }}");
    let _ = writeln!(out, "      }} else if (__builtin_expect(_pic->entries[3].shape_id != 0u && ((uint32_t)_ghdr & FLAG_FROZEN) == 0u, 0)) {{");
    let _ = writeln!(out, "          if (inline_mega_put_key(vm, cage, _go, _g, (uint32_t)_ghdr, _sh, (vm->cur_module_id << 16) | {atom}u, r{val})) _hit = 1;");
    let _ = writeln!(out, "      }}");
    let _ = write!(out, "      if (__builtin_expect(!_hit, 0)) {{ ");
    ctx.spill(out, live_after, pc);
    let _ = write!(out, " _pic->entries[0].shape_id = 0u; (void)ibex_slow_put_by_id(vm, PTAG_OBJECT | (uint64_t)vm->global_obj, r{val}, {atom}u, _pic); ");
    ctx.check_slow(out, inst_idx, pc, live_after);
    let _ = writeln!(out, " }} }}");
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_get_by_val(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    inst_idx: usize,
    pc: usize,
    dst: u8,
    obj: u8,
    key: u8,
    live_after: RegSet,
) {
    if let Some((lid, s)) = ctx.ta_plan.sites[inst_idx] {
        let prefix = ctx.prefix;
        let rw = if ctx.ta_plan.loops[lid].slots[s].needs_rw { 1 } else { 0 };
        let ok_bit = 1u32 << (s * 2);
        let tried_bit = 1u32 << (s * 2 + 1);
        let key_ok = if ctx.num_plan.is_num(inst_idx, key) {
            "1".to_owned()
        } else {
            format!("r{key} < FIRST_TAG_BITS")
        };
        let _ = writeln!(out, "    {{ int _tah_hit = 0;");
        let _ = writeln!(out, "      if (__builtin_expect((_tah_ok_{lid} & {tried_bit}u) == 0u, 0)) {{");
        let _ = writeln!(out, "          _tah_ok_{lid} |= {tried_bit}u;");
        let _ = writeln!(out, "          if ({prefix}_ta_hoist_resolve(vm, cage, r{obj}, {rw}, &_tah_dp_{lid}_{s}, &_tah_len_{lid}_{s}, &_tah_tk_{lid}_{s})) _tah_ok_{lid} |= {ok_bit}u;");
        let _ = writeln!(out, "      }}");
        let _ = writeln!(out, "      if (__builtin_expect((_tah_ok_{lid} & {ok_bit}u) != 0u && ({key_ok}), 1)) {{");
        let _ = writeln!(out, "          double _kd = u64_to_f64(r{key});");
        let _ = writeln!(out, "          if (__builtin_expect(_kd >= 0.0 && _kd <= 2147483647.0, 1)) {{");
        let _ = writeln!(out, "              int32_t _si = (int32_t)_kd; uint32_t _idx = (uint32_t)_si;");
        let _ = writeln!(out, "              if (__builtin_expect((double)_si == _kd && _idx < _tah_len_{lid}_{s}, 1)) {{");
        let _ = writeln!(out, "                  r{dst} = {prefix}_ta_hoist_load(_tah_dp_{lid}_{s}, _tah_tk_{lid}_{s}, _idx); _tah_hit = 1;");
        let _ = writeln!(out, "              }}");
        let _ = writeln!(out, "          }}");
        let _ = writeln!(out, "      }}");
        let _ = writeln!(out, "      if (__builtin_expect(!_tah_hit, 0)) {{");
        let _ = writeln!(out, "          uint64_t _cr = ETAG_UNDEFINED;");
        if !ctx.compact_ics {
            let key_cond = if ctx.num_plan.is_num(inst_idx, key) {
                format!("(r{obj} & PTAG_MASK) == PTAG_OBJECT")
            } else {
                format!("((r{obj} & PTAG_MASK) == PTAG_OBJECT) & (r{key} < FIRST_TAG_BITS)")
            };
            let _ = writeln!(out, "          int _gbv_hit = 0;");
            let _ = writeln!(out, "          if (__builtin_expect({key_cond}, 1)) {{");
            let _ = writeln!(out, "              const uint8_t *_o = cage + (uint32_t)r{obj}; uint64_t _oh; memcpy(&_oh, _o, 8); double _kd = u64_to_f64(r{key});");
            let _ = writeln!(out, "              if (__builtin_expect(((uint32_t)_oh & 0xffu) == CELL_ARRAY && _kd >= 0.0 && _kd <= 2147483647.0, 1)) {{");
            let _ = writeln!(out, "                  int32_t _si = (int32_t)_kd; uint32_t _idx = (uint32_t)_si;");
            let _ = writeln!(out, "                  if (__builtin_expect((double)_si == _kd && _idx < (uint32_t)(_oh >> 32), 1)) {{");
            let _ = writeln!(out, "                      uint32_t _st; memcpy(&_st, _o + 12, 4); uint16_t _ek = (uint16_t)(((uint32_t)_oh) >> 16);");
            let _ = writeln!(out, "                      if (__builtin_expect(_st != 0u, 1)) {{");
            let _ = writeln!(out, "                          if (_ek == 1u) {{ uint32_t _sl; memcpy(&_sl, cage + _st + 8, 4); if (__builtin_expect(_idx < _sl, 1)) {{ uint32_t _sv; memcpy(&_sv, cage + _st + 16 + (size_t)_idx * 4u, 4); if (__builtin_expect(_sv != SV_EMPTY, 1)) {{ _cr = unpack_sv(cage, _sv); _gbv_hit = 1; }} }} }}");
            let _ = writeln!(out, "                          else if (_ek == 0u) {{ uint32_t _dl; memcpy(&_dl, cage + _st + 8, 4); if (__builtin_expect(_idx < _dl, 1)) {{ double _dv; memcpy(&_dv, cage + _st + 16 + (size_t)_idx * 8u, 8); _cr = f64_to_u64(_dv); _gbv_hit = 1; }} }}");
            let _ = writeln!(out, "                      }}");
            let _ = writeln!(out, "                  }}");
            let _ = writeln!(out, "              }}");
            if !ctx.num_plan.is_num(inst_idx, key) {
                let _ = writeln!(out, "          }} else if (((r{obj} & PTAG_MASK) == PTAG_OBJECT) & ((r{key} & PTAG_MASK) == PTAG_STRING)) {{");
                let _ = writeln!(out, "              uint8_t *_o = cage + (uint32_t)r{obj}; uint32_t _m; memcpy(&_m, _o, 4);");
                let _ = writeln!(out, "              if (__builtin_expect((_m & 0xffu) == CELL_OBJECT, 1)) {{ uint32_t _sh; memcpy(&_sh, _o + 4, 4); const ByValEntry *_be = inline_by_val_lookup_2way(vm, cage, vm->by_val_get, _sh, (uint32_t)r{key}); if (__builtin_expect(_be != NULL && inline_by_val_get_read(cage, _o, _m >> 16, _be, &_cr), 1)) _gbv_hit = 1; }}");
            }
            let _ = writeln!(out, "          }}");
            let _ = write!(out, "          if (__builtin_expect(!_gbv_hit && !{prefix}_compact_get_by_val(vm, cage, r{obj}, r{key}, &_cr), 0)) {{ ");
        } else {
            let _ = write!(out, "          if (__builtin_expect(!{prefix}_compact_get_by_val(vm, cage, r{obj}, r{key}, &_cr), 0)) {{ ");
        }
        ctx.spill(out, live_after, pc);
        let _ = write!(out, " _cr = ibex_slow_get_by_val(vm, r{obj}, r{key}); ");
        ctx.check_slow(out, inst_idx, pc, live_after);
        let _ = writeln!(out, " }} r{dst} = _cr;");
        let _ = writeln!(out, "      }} }}");
        return;
    }
    if ctx.compact_ics {
        let prefix = ctx.prefix;
        // @ref LLP 0007.008#2-aot-inline-getbyval-cell_array--1-arg-stringprototypeindexofincludes — inline dense CELL_ARRAY GetByVal probe
        if !ctx.use_ool_helpers {
            let key_cond = if ctx.num_plan.is_num(inst_idx, key) {
                format!("(r{obj} & PTAG_MASK) == PTAG_OBJECT")
            } else {
                format!("((r{obj} & PTAG_MASK) == PTAG_OBJECT) & (r{key} < FIRST_TAG_BITS)")
            };
            let _ = writeln!(out, "    {{ uint64_t _cr = ETAG_UNDEFINED; int _gbv_hit = 0;");
            let _ = writeln!(out, "      if (__builtin_expect({key_cond}, 1)) {{");
            let _ = writeln!(out, "          const uint8_t *_o = cage + (uint32_t)r{obj}; uint64_t _oh; memcpy(&_oh, _o, 8); double _kd = u64_to_f64(r{key});");
            let _ = writeln!(out, "          if (__builtin_expect(((uint32_t)_oh & 0xffu) == CELL_ARRAY && _kd >= 0.0 && _kd <= 2147483647.0, 1)) {{");
            let _ = writeln!(out, "              int32_t _si = (int32_t)_kd; uint32_t _idx = (uint32_t)_si;");
            let _ = writeln!(out, "              if (__builtin_expect((double)_si == _kd && _idx < (uint32_t)(_oh >> 32), 1)) {{");
            let _ = writeln!(out, "                  uint32_t _st; memcpy(&_st, _o + 12, 4); uint16_t _ek = (uint16_t)(((uint32_t)_oh) >> 16);");
            let _ = writeln!(out, "                  if (__builtin_expect(_st != 0u, 1)) {{");
            let _ = writeln!(out, "                      if (_ek == 1u) {{ uint32_t _sl; memcpy(&_sl, cage + _st + 8, 4); if (__builtin_expect(_idx < _sl, 1)) {{ uint32_t _sv; memcpy(&_sv, cage + _st + 16 + (size_t)_idx * 4u, 4); if (__builtin_expect(_sv != SV_EMPTY, 1)) {{ _cr = unpack_sv(cage, _sv); _gbv_hit = 1; }} }} }}");
            let _ = writeln!(out, "                      else if (_ek == 0u) {{ uint32_t _dl; memcpy(&_dl, cage + _st + 8, 4); if (__builtin_expect(_idx < _dl, 1)) {{ double _dv; memcpy(&_dv, cage + _st + 16 + (size_t)_idx * 8u, 8); _cr = f64_to_u64(_dv); _gbv_hit = 1; }} }}");
            let _ = writeln!(out, "                  }}");
            let _ = writeln!(out, "              }}");
            let _ = writeln!(out, "          }}");
            if !ctx.num_plan.is_num(inst_idx, key) {
                let _ = writeln!(out, "      }} else if (((r{obj} & PTAG_MASK) == PTAG_OBJECT) & ((r{key} & PTAG_MASK) == PTAG_STRING)) {{");
                let _ = writeln!(out, "          uint8_t *_o = cage + (uint32_t)r{obj}; uint32_t _m; memcpy(&_m, _o, 4);");
                let _ = writeln!(out, "          if (__builtin_expect((_m & 0xffu) == CELL_OBJECT, 1)) {{ uint32_t _sh; memcpy(&_sh, _o + 4, 4); const ByValEntry *_be = inline_by_val_lookup_2way(vm, cage, vm->by_val_get, _sh, (uint32_t)r{key}); if (__builtin_expect(_be != NULL && inline_by_val_get_read(cage, _o, _m >> 16, _be, &_cr), 1)) _gbv_hit = 1; }}");
            }
            let _ = writeln!(out, "      }}");
            let _ = write!(out, "      if (__builtin_expect(!_gbv_hit && !{prefix}_compact_get_by_val(vm, cage, r{obj}, r{key}, &_cr), 0)) {{ ");
        } else {
            let _ = write!(out, "    {{ uint64_t _cr = ETAG_UNDEFINED; if (__builtin_expect(!{prefix}_compact_get_by_val(vm, cage, r{obj}, r{key}, &_cr), 0)) {{ ");
        }
        ctx.spill(out, live_after, pc);
        let _ = write!(out, " _cr = ibex_slow_get_by_val(vm, r{obj}, r{key}); ");
        ctx.check_slow(out, inst_idx, pc, live_after);
        let _ = writeln!(out, " }} r{dst} = _cr; }}");
        return;
    }
    let _ = writeln!(out, "    {{ int _hit = 0;");
    let _ = writeln!(out, "      if (__builtin_expect(((r{obj} & PTAG_MASK) == PTAG_OBJECT) & (r{key} < FIRST_TAG_BITS), 1)) {{");
    let _ = writeln!(out, "          uint8_t *_o = cage + (uint32_t)r{obj}; uint32_t _m; memcpy(&_m, _o, 4); uint32_t _k = _m & 0xffu;");
    let _ = writeln!(out, "          double _kd = u64_to_f64(r{key});");
    let _ = writeln!(out, "          if (__builtin_expect(_kd >= 0.0 && _kd <= 2147483647.0, 1)) {{");
    let _ = writeln!(out, "              int32_t _si = (int32_t)_kd;");
    let _ = writeln!(out, "              if (__builtin_expect((double)_si == _kd, 1)) {{");
    let _ = writeln!(out, "                  uint32_t _idx = (uint32_t)_si, _len; memcpy(&_len, _o + 4, 4);");
    let _ = writeln!(out, "                  if (_k == CELL_ARRAY && _idx < _len) {{");
    let _ = writeln!(out, "                      uint32_t _st; memcpy(&_st, _o + 12, 4); uint16_t _ek = (uint16_t)(_m >> 16);");
    let _ = writeln!(out, "                      if (__builtin_expect(_st != 0u, 1)) {{");
    let _ = writeln!(out, "                          if (_ek == 0u) {{ uint32_t _dl; memcpy(&_dl, cage + _st + 8, 4); if (__builtin_expect(_idx < _dl, 1)) {{ double _dv; memcpy(&_dv, cage + _st + 16 + (size_t)_idx * 8u, 8); r{dst} = f64_to_u64(_dv); _hit = 1; }} }}");
    let _ = writeln!(out, "                          else {{ uint32_t _sl; memcpy(&_sl, cage + _st + 8, 4); if (__builtin_expect(_idx < _sl, 1)) {{ uint32_t _sv; memcpy(&_sv, cage + _st + 16 + (size_t)_idx * 4u, 4); if (__builtin_expect(_sv != SV_EMPTY, 1)) {{ r{dst} = unpack_sv(cage, _sv); _hit = 1; }} }} }}");
    let _ = writeln!(out, "                      }}");
    let _ = writeln!(out, "                  }} else if (_k == CELL_TYPED_ARRAY && _idx < _len) {{");
    let _ = writeln!(out, "                      uint64_t _tv; if (inline_ta_get(vm, cage, _o, _m, _idx, &_tv)) {{ r{dst} = _tv; _hit = 1; }}");
    let _ = writeln!(out, "                  }}");
    let _ = writeln!(out, "              }}");
    let _ = writeln!(out, "          }}");
    let _ = writeln!(out, "      }} else if (((r{obj} & PTAG_MASK) == PTAG_STRING) & (r{key} < UINT64_C(0x41e0000000000000))) {{");
    let _ = writeln!(out, "          double _kd = u64_to_f64(r{key}); int32_t _si = (int32_t)_kd;");
    let _ = writeln!(out, "          if (__builtin_expect((double)_si == _kd, 1)) {{");
    let _ = writeln!(out, "              uint32_t _idx = (uint32_t)_si; const uint8_t *_sc = cage + (uint32_t)r{obj}; uint64_t _shdr; memcpy(&_shdr, _sc, 8);");
    let _ = writeln!(out, "              if (__builtin_expect(((uint32_t)_shdr & (0xffu | FLAG_TWO_BYTE)) == CELL_STRING_INLINE && _idx < (uint32_t)(_shdr >> 32), 1)) {{");
    let _ = writeln!(out, "                  uint8_t _cu = _sc[16 + _idx];");
    let _ = writeln!(out, "                  if (__builtin_expect(_cu < 128u && vm->ascii_chars[_cu] != 0u, 1)) {{ r{dst} = PTAG_STRING | (uint64_t)vm->ascii_chars[_cu]; _hit = 1; }}");
    let _ = writeln!(out, "              }}");
    let _ = writeln!(out, "          }}");
    let _ = writeln!(out, "      }} else if (((r{obj} & PTAG_MASK) == PTAG_OBJECT) & ((r{key} & PTAG_MASK) == PTAG_STRING)) {{");
    let _ = writeln!(out, "          uint8_t *_o = cage + (uint32_t)r{obj}; uint32_t _m; memcpy(&_m, _o, 4);");
    let _ = writeln!(out, "          if (__builtin_expect((_m & 0xffu) == CELL_OBJECT, 1)) {{");
    let _ = writeln!(out, "              uint32_t _sh; memcpy(&_sh, _o + 4, 4); uint32_t _kp = (uint32_t)r{key};");
    let _ = writeln!(out, "              const ByValEntry *_be = inline_by_val_lookup_2way(vm, cage, vm->by_val_get, _sh, _kp);");
    let _ = writeln!(out, "              if (__builtin_expect(_be != NULL, 1)) {{ uint64_t _bv; if (__builtin_expect(inline_by_val_get_read(cage, _o, _m >> 16, _be, &_bv), 1)) {{ r{dst} = _bv; _hit = 1; }} }}");
    let _ = writeln!(out, "          }}");
    let _ = writeln!(out, "      }}");
    let _ = write!(out, "      if (__builtin_expect(!_hit, 0)) {{ ");
    ctx.spill(out, live_after, pc);
    let _ = write!(out, " uint64_t _r = ibex_slow_get_by_val(vm, r{obj}, r{key}); ");
    ctx.check_slow(out, inst_idx, pc, live_after);
    let _ = writeln!(out, " r{dst} = _r; }} }}");
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_put_by_val(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    inst_idx: usize,
    pc: usize,
    obj: u8,
    key: u8,
    val: u8,
    live_after: RegSet,
) {
    if let Some((lid, s)) = ctx.ta_plan.sites[inst_idx] {
        let prefix = ctx.prefix;
        let ok_bit = 1u32 << (s * 2);
        let tried_bit = 1u32 << (s * 2 + 1);
        let key_ok = if ctx.num_plan.is_num(inst_idx, key) {
            "1".to_owned()
        } else {
            format!("r{key} < FIRST_TAG_BITS")
        };
        let val_ok = if ctx.num_plan.is_num(inst_idx, val) {
            "1".to_owned()
        } else {
            format!("r{val} < FIRST_TAG_BITS")
        };
        let _ = writeln!(out, "    {{ int _tah_hit = 0;");
        let _ = writeln!(out, "      if (__builtin_expect((_tah_ok_{lid} & {tried_bit}u) == 0u, 0)) {{");
        let _ = writeln!(out, "          _tah_ok_{lid} |= {tried_bit}u;");
        let _ = writeln!(out, "          if ({prefix}_ta_hoist_resolve(vm, cage, r{obj}, 1, &_tah_dp_{lid}_{s}, &_tah_len_{lid}_{s}, &_tah_tk_{lid}_{s})) _tah_ok_{lid} |= {ok_bit}u;");
        let _ = writeln!(out, "      }}");
        let _ = writeln!(out, "      if (__builtin_expect((_tah_ok_{lid} & {ok_bit}u) != 0u && ({key_ok}) && ({val_ok}), 1)) {{");
        let _ = writeln!(out, "          double _kd = u64_to_f64(r{key});");
        let _ = writeln!(out, "          if (__builtin_expect(_kd >= 0.0 && _kd <= 2147483647.0, 1)) {{");
        let _ = writeln!(out, "              int32_t _si = (int32_t)_kd; uint32_t _idx = (uint32_t)_si;");
        let _ = writeln!(out, "              if (__builtin_expect((double)_si == _kd && _idx < _tah_len_{lid}_{s}, 1)) {{");
        let _ = writeln!(out, "                  {prefix}_ta_hoist_store(_tah_dp_{lid}_{s}, _tah_tk_{lid}_{s}, _idx, u64_to_f64(r{val})); _tah_hit = 1;");
        let _ = writeln!(out, "              }}");
        let _ = writeln!(out, "          }}");
        let _ = writeln!(out, "      }}");
        let _ = writeln!(out, "      if (__builtin_expect(!_tah_hit, 0)) {{");
        let _ = write!(out, "          if (__builtin_expect(!{prefix}_compact_put_by_val(vm, cage, r{obj}, r{key}, r{val}), 0)) {{ ");
        ctx.spill(out, live_after, pc);
        let _ = write!(out, " (void)ibex_slow_put_by_val(vm, r{obj}, r{key}, r{val}); ");
        ctx.check_slow(out, inst_idx, pc, live_after);
        let _ = writeln!(out, " }}");
        let _ = writeln!(out, "      }} }}");
        return;
    }
    if ctx.compact_ics {
        let prefix = ctx.prefix;
        let _ = write!(out, "    {{ if (__builtin_expect(!{prefix}_compact_put_by_val(vm, cage, r{obj}, r{key}, r{val}), 0)) {{ ");
        ctx.spill(out, live_after, pc);
        let _ = write!(out, " (void)ibex_slow_put_by_val(vm, r{obj}, r{key}, r{val}); ");
        ctx.check_slow(out, inst_idx, pc, live_after);
        let _ = writeln!(out, " }} }}");
        return;
    }
    let _ = writeln!(out, "    {{ int _hit = 0;");
    let _ = writeln!(out, "      if (__builtin_expect(((r{obj} & PTAG_MASK) == PTAG_OBJECT) & (r{key} < FIRST_TAG_BITS), 1)) {{");
    let _ = writeln!(out, "          uint8_t *_o = cage + (uint32_t)r{obj}; uint32_t _m; memcpy(&_m, _o, 4); uint32_t _k = _m & 0xffu;");
    let _ = writeln!(out, "          double _kd = u64_to_f64(r{key});");
    let _ = writeln!(out, "          if (__builtin_expect(_kd >= 0.0 && _kd <= 2147483647.0, 1)) {{");
    let _ = writeln!(out, "              int32_t _si = (int32_t)_kd;");
    let _ = writeln!(out, "              if (__builtin_expect((double)_si == _kd, 1)) {{");
    let _ = writeln!(out, "                  uint32_t _idx = (uint32_t)_si, _len; memcpy(&_len, _o + 4, 4);");
    let _ = writeln!(out, "                  if (_k == CELL_TYPED_ARRAY && (_m & FLAG_FROZEN) == 0u && _idx < _len) {{");
    let _ = writeln!(out, "                      if (inline_ta_put(vm, cage, _o, _m, _idx, r{val})) _hit = 1;");
    let _ = writeln!(out, "                  }} else if (_k == CELL_ARRAY && (_m & (FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS)) == 0u && _idx < _len) {{");
    let _ = writeln!(out, "                      uint32_t _st; memcpy(&_st, _o + 12, 4); uint16_t _ek = (uint16_t)(_m >> 16);");
    let _ = writeln!(out, "                      if (__builtin_expect(_st != 0u, 1)) {{");
    let _ = writeln!(out, "                          if (_ek == 0u && r{val} < FIRST_TAG_BITS) {{");
    let _ = writeln!(out, "                              uint32_t _dl; memcpy(&_dl, cage + _st + 8, 4);");
    let _ = writeln!(out, "                              if (_idx < _dl) {{ double _dv = u64_to_f64(r{val}); memcpy(cage + _st + 16 + (size_t)_idx * 8u, &_dv, 8); _hit = 1; }}");
    let _ = writeln!(out, "                          }} else if (_ek == 1u || _ek == 2u) {{");
    let _ = writeln!(out, "                              if (__builtin_expect(inline_arr_sv_put_fast(vm, cage, _o, _ek, _st, _idx, r{val}), 1)) _hit = 1;");
    let _ = writeln!(out, "                          }}");
    let _ = writeln!(out, "                      }}");
    let _ = writeln!(out, "                  }} else if (_k == CELL_ARRAY && _idx == _len && (_m & (FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS)) == 0u) {{");
    let _ = writeln!(out, "                      if (ibex_try_put_arr_append(vm, cage, (uint32_t)r{obj}, _o, _m, _len, r{val})) _hit = 1;");
    let _ = writeln!(out, "                  }}");
    let _ = writeln!(out, "              }}");
    let _ = writeln!(out, "          }}");
    let _ = writeln!(out, "      }} else if (((r{obj} & PTAG_MASK) == PTAG_OBJECT) & ((r{key} & PTAG_MASK) == PTAG_STRING)) {{");
    let _ = writeln!(out, "          uint32_t _off = (uint32_t)r{obj}; uint8_t *_o = cage + _off; uint32_t _m; memcpy(&_m, _o, 4);");
    let _ = writeln!(out, "          if (__builtin_expect((_m & (0xffu | FLAG_FROZEN)) == CELL_OBJECT, 1)) {{");
    let _ = writeln!(out, "              uint32_t _sh; memcpy(&_sh, _o + 4, 4); uint32_t _kp = (uint32_t)r{key};");
    let _ = writeln!(out, "              const ByValEntry *_be = inline_by_val_lookup_2way(vm, cage, vm->by_val_put, _sh, _kp);");
    let _ = writeln!(out, "              if (__builtin_expect(_be != NULL && inline_by_val_put_apply(vm, cage, _off, _o, _m, _be, r{val}), 1)) {{ _hit = 1; }}");
    let _ = writeln!(out, "          }}");
    let _ = writeln!(out, "      }}");
    let _ = write!(out, "      if (__builtin_expect(!_hit, 0)) {{ ");
    ctx.spill(out, live_after, pc);
    let _ = write!(out, " (void)ibex_slow_put_by_val(vm, r{obj}, r{key}, r{val}); ");
    ctx.check_slow(out, inst_idx, pc, live_after);
    let _ = writeln!(out, " }} }}");
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_array_push(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    inst_idx: usize,
    pc: usize,
    arr: u8,
    val: u8,
    live_after: RegSet,
) {
    let _ = writeln!(out, "    {{ int _hit = 0;");
    let _ = writeln!(out, "      if (__builtin_expect((r{arr} & PTAG_MASK) == PTAG_OBJECT, 1)) {{");
    let _ = writeln!(out, "          uint8_t *_ar = cage + (uint32_t)r{arr}; uint32_t _m, _pr; memcpy(&_m, _ar, 4); memcpy(&_pr, _ar + 16, 4);");
    let _ = writeln!(out, "          if (__builtin_expect((_m & (0xffu | FLAG_FROZEN)) == CELL_ARRAY && _pr == 0u, 1)) {{");
    let _ = writeln!(out, "              uint32_t _len, _st; memcpy(&_len, _ar + 4, 4); memcpy(&_st, _ar + 12, 4); uint16_t _ek = (uint16_t)(_m >> 16);");
    let _ = writeln!(out, "              if (_ek == 0u) {{");
    let _ = writeln!(out, "                  if (_st != 0u && r{val} < FIRST_TAG_BITS) {{");
    let _ = writeln!(out, "                      uint8_t *_da = cage + _st; uint32_t _cap; memcpy(&_cap, _da + 4, 4);");
    let _ = writeln!(out, "                      if (__builtin_expect(_len < _cap, 1)) {{ double _d = u64_to_f64(r{val}); uint32_t _nl = _len + 1u; memcpy(_da + 16 + (size_t)_len * 8u, &_d, 8); memcpy(_da + 8, &_nl, 4); memcpy(_ar + 4, &_nl, 4); _hit = 1; }}");
    let _ = writeln!(out, "                  }} else if (_len == 0u && !vm->gc_stress && vm->nursery_ptr + 32u <= vm->nursery_end) {{");
    let _ = writeln!(out, "                      uint32_t _sv;");
    let _ = writeln!(out, "                      if (pack_sv_noalloc(r{val}, &_sv)) {{");
    let _ = writeln!(out, "                          uint32_t _noff = vm->nursery_ptr; vm->nursery_ptr = _noff + 32u; uint8_t *_nst = cage + _noff;");
    let _ = writeln!(out, "                          uint64_t _nh0 = (uint64_t)CELL_SV_ARRAY | (4ull << 32), _nh1 = 1ull;");
    let _ = writeln!(out, "                          uint64_t _nh2 = (uint64_t)_sv | ((uint64_t)SV_EMPTY << 32), _nh3 = (uint64_t)SV_EMPTY | ((uint64_t)SV_EMPTY << 32);");
    let _ = writeln!(out, "                          memcpy(_nst, &_nh0, 8); memcpy(_nst + 8, &_nh1, 8); memcpy(_nst + 16, &_nh2, 8); memcpy(_nst + 24, &_nh3, 8);");
    let _ = writeln!(out, "                          uint32_t _nm = (_m & 0xffffu) | (1u << 16), _one = 1u;");
    let _ = writeln!(out, "                          memcpy(_ar, &_nm, 4); memcpy(_ar + 4, &_one, 4); memcpy(_ar + 12, &_noff, 4);");
    let _ = writeln!(out, "                          check_write_barrier(vm, cage, (uint32_t)r{arr}, _noff); _hit = 1;");
    let _ = writeln!(out, "                      }}");
    let _ = writeln!(out, "                  }}");
    let _ = writeln!(out, "              }} else if (_st != 0u && _ek != 0u) {{");
    let _ = writeln!(out, "                  uint8_t *_sva = cage + _st; uint32_t _cap; memcpy(&_cap, _sva + 4, 4); uint32_t _sv;");
    let _ = writeln!(out, "                  if (__builtin_expect(_len < _cap && try_pack_sv_fast(vm, cage, r{val}, &_sv), 1)) {{");
    let _ = writeln!(out, "                      uint32_t _nl = _len + 1u;");
    let _ = writeln!(out, "                      memcpy(_sva + 16 + (size_t)_len * 4u, &_sv, 4); memcpy(_sva + 8, &_nl, 4); memcpy(_ar + 4, &_nl, 4);");
    let _ = writeln!(out, "                      check_write_barrier(vm, cage, _st, _sv); _hit = 1;");
    let _ = writeln!(out, "                  }}");
    let _ = writeln!(out, "              }}");
    let _ = writeln!(out, "          }}");
    let _ = writeln!(out, "      }}");
    let _ = write!(out, "      if (__builtin_expect(!_hit, 0)) {{ ");
    ctx.spill(out, live_after, pc);
    let _ = write!(out, " (void)ibex_slow_array_push(vm, r{arr}, r{val}); ");
    ctx.check_slow(out, inst_idx, pc, live_after);
    let _ = writeln!(out, " }} }}");
}
