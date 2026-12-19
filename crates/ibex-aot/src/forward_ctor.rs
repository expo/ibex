//! Speculative constructors delegating to an initializer via Function.prototype.apply.
//! @ref LLP 0004#settled-decisions-post-blind-panel — rollback before the first safepoint.
use crate::analyze::{DecodedOp::*, FuncAnalysis};
use std::fmt::Write;

fn forwarding(fa: &FuncAnalysis) -> Option<(u16, u8, u16, u8)> {
    if fa.insts.len() != 8
        || !fa.handlers.is_empty()
        || fa.meta.num_params != 0
        || fa.meta.num_regs > 24
        || fa.meta.flags != ibex_bc::FUNC_FLAG_NEEDS_ARGC
    {
        return None;
    }
    let ops: [_; 8] = std::array::from_fn(|i| fa.insts[i].op);
    let [
        NewRestArray {
            dst: rest,
            start: 0,
        },
        LoadThis(receiver),
        Mov { dst: tmp, src },
        CallBuiltin {
            dst: argv,
            bid: 502,
            base,
            argc: 1,
        },
        GetById {
            dst: init,
            obj,
            atom,
            ic,
        },
        GetById {
            dst: apply,
            obj: method,
            atom: apply_atom,
            ic: apply_ic,
        },
        CallThis2 {
            callee,
            this_r,
            a0,
            a1,
            ..
        },
        RetUndef,
    ] = ops
    else {
        return None;
    };
    if rest == receiver
        || src != rest
        || tmp != base
        || tmp == receiver
        || obj != receiver
        || method != init
        || callee != apply
        || this_r != init
        || a0 != receiver
        || a1 != argv
    {
        return None;
    }
    let live = [receiver, argv, init, apply];
    if live.iter().enumerate().any(|(i, r)| live[..i].contains(r)) {
        return None;
    }
    Some((atom, ic, apply_atom, apply_ic))
}

// @ref LLP 0004#forwarding-constructors-2026-12-12 — one inner allocation,
// followed by the only visible store, onto the fresh outer receiver.
fn nested(fa: &FuncAnalysis, prefix: &str, scalar: bool) -> Option<String> {
    if fa.meta.flags != 0
        || !fa.handlers.is_empty()
        || fa.meta.num_regs > 24
        || fa.meta.num_params > 4
        || fa.insts.len() > 24
    {
        return None;
    }
    let ops: Vec<_> = fa.insts.iter().map(|i| i.op).collect();
    let [
        LoadThis(this),
        reads @ ..,
        Construct { dst, base, argc },
        PutById { obj, val, ic, .. },
        RetUndef,
    ] = ops.as_slice()
    else {
        return None;
    };
    if this != obj || dst != val || dst == this || *argc > 4 {
        return None;
    }
    // Keep the receiver private until the final store, including across
    // calls whose initializer might retain or change one of its arguments.
    for &op in &ops[1..ops.len() - 2] {
        let (uses, defs) = crate::analyze::op_use_def(op, fa.meta.num_regs);
        if uses.contains(*this) || defs.contains(*this) {
            return None;
        }
    }
    let id = fa.fn_id;
    let params = fa.meta.num_params;
    let mut body = format!(
        "        case {id}u: {{ /* nested initializer */
            if (im->aot_fn != {prefix}_fn_{id}) return 0;
            uint64_t r[24];
            for (unsigned j=0;j<24;++j) r[j] = j < argc && j < {params}u ? args[j] : ETAG_UNDEFINED;
"
    );
    for &op in reads {
        let (reg, rhs) = match op {
            LoadZero(r) => (r, "0".to_owned()),
            LoadUndef(r) => (r, "ETAG_UNDEFINED".to_owned()),
            LoadNull(r) => (r, "ETAG_NULL".to_owned()),
            Mov { dst, src } => (dst, format!("r[{src}]")),
            GetGlobalById { dst, ic, .. } => {
                let _ = writeln!(
                    body,
                    "            {{
                const PicEntry *e = &im->ics[{ic}].entries[0];
                const uint8_t *g = cage + vm->global_obj;
                uint32_t cap = rd_u32(g) >> 16, slot = e->slot;
                if (!e->shape_id || e->shape_id != rd_u32(g+4)) return 0;
                if ((e->kind_epoch & 255u) == PIC_OWN_OVERFLOW) slot += cap;
                else if ((e->kind_epoch & 255u) != PIC_OWN_INLINE || slot >= cap) return 0;
                if (!inline_read_own_slot(cage,g,cap,slot,&r[{dst}])) return 0;
            }}"
                );
                continue;
            }
            // The initializer can only pass these values to a child or
            // use them as a receiver. Speculate on own object slots and
            // let ordinary construction handle getters or other values.
            GetById { dst, obj, ic, .. } if scalar => {
                let _ = writeln!(
                    body,
                    "            if (!aot_scalar_object(cage,r[{obj}],&im->ics[{ic}],&r[{dst}])) return 0;"
                );
                continue;
            }
            GetById { dst, obj, atom, ic } => {
                let _ = writeln!(
                    body,
                    "            if (ibex_aot_compact_get_by_id(vm,cage,r[{obj}],{atom},&im->ics[{ic}],&r[{dst}]) != 1) return 0;"
                );
                continue;
            }
            _ => return None,
        };
        let _ = writeln!(body, "            r[{reg}] = {rhs};");
    }
    let first = usize::from(*base) + 2;
    if first + usize::from(*argc) > 24 {
        return None;
    }
    // A successful inner initializer may have committed a final external
    // store. Validate the outer transition first so no bailout can follow it.
    let _ = writeln!(
        body,
        "            uint8_t *o = cage + (uint32_t)instance;
            const PicEntry *put = &im->ics[{ic}].entries[0];
            if (mode == -2) {{
                // A virtual nested record cannot invoke an effectful child.
                // Validate the numeric child and the outer add transition.
                uint64_t shape;
                if (put->shape_id!=rd_u32(cl+12) || !put->aux_u32 ||
                    put->kind_epoch!=(PIC_ADD_INLINE|(vm->proto_epoch<<8)) ||
                    put->slot>=fm->ctor_inline_cap ||
                    {prefix}_forward(vm,cage,r[{base}],r+{first},{argc},-1,&shape)!=2) return 0;
                *result=((uint64_t)fm->ctor_inline_cap<<32)|put->aux_u32;
                return 4;
            }}
            if (put->shape_id != rd_u32(o+4) || (put->kind_epoch & 255u) != PIC_ADD_INLINE ||
                (put->kind_epoch >> 8) != (vm->proto_epoch & 0x00ffffffu) ||
                put->slot >= (rd_u32(o) >> 16)) return 0;
            uint64_t child;
            if ({prefix}_forward(vm,cage,r[{base}],r+{first},{argc},0,&child) != 2) return 0;
            uint32_t v = (uint32_t)child | STAG_OBJECT;
            memcpy(o + OFF_OBJ_SLOTS + put->slot * 4u, &v, 4);
            memcpy(o + OFF_HDR_EXTRA, &put->aux_u32, 4);
            *result = instance; return 4;
        }}"
    );
    Some(body)
}

// @ref LLP 0004#property-loops-2026-12-12 — numeric defaulting initializers.
// Track parameter copies through zero defaults. Branches must join at
// the instruction immediately after the default, with no side effects.
pub(crate) fn default_fields(fa: &FuncAnalysis) -> bool {
    if fa.meta.flags != 0
        || !fa.handlers.is_empty()
        || !(2..=4).contains(&fa.meta.num_params)
        || fa.meta.num_regs > 24
        || fa.insts.len() > 32
    {
        return false;
    }
    #[derive(Clone, Copy, PartialEq)]
    enum Value {
        Unknown,
        Receiver,
        Arg(u8),
        Defaulted(u8),
    }
    use Value::*;
    let mut regs = [Unknown; 24];
    for i in 0..fa.meta.num_params {
        regs[i as usize] = Arg(i as u8);
    }
    let ins = &fa.insts;
    let mut next = 0u8;
    let mut i = 0;
    while i < ins.len() {
        match ins[i].op {
            LoadThis(r) => regs[r as usize] = Receiver,
            Mov { dst, src } => regs[dst as usize] = regs[src as usize],
            JTrue { cond, target } if i + 2 < ins.len() && target == ins[i + 2].pc => {
                let Arg(a) = regs[cond as usize] else {
                    return false;
                };
                if !matches!(ins[i+1].op,LoadZero(r) if r==cond) {
                    return false;
                }
                regs[cond as usize] = Defaulted(a);
                i += 1;
            }
            JFalse { cond, target } if i + 4 < ins.len() && target == ins[i + 3].pc => {
                let Arg(a) = regs[cond as usize] else {
                    return false;
                };
                let Mov { dst, src } = ins[i + 1].op else {
                    return false;
                };
                if src != cond
                    || !matches!(ins[i+2].op,Jmp{target} if target==ins[i+4].pc)
                    || !matches!(ins[i+3].op,LoadZero(r) if r==dst)
                {
                    return false;
                }
                regs[dst as usize] = Defaulted(a);
                i += 3;
            }
            PutById { obj, val, ic, .. }
                if ic == next
                    && regs[obj as usize] == Receiver
                    && regs[val as usize] == Defaulted(next) =>
            {
                next += 1
            }
            RetUndef => return i + 1 == ins.len() && u16::from(next) == fa.meta.num_params,
            _ => return false,
        }
        i += 1;
    }
    false
}

// @ref LLP 0004#forwarding-constructors-2026-12-12 — a live sequence of
// property additions proves the exact atom to slot mapping. Attach the
// initializer ID to the virtual shape so readers need no independent PIC.
fn numeric_fields(out: &mut String, analyses: &[Option<FuncAnalysis>], prefix: &str) -> String {
    let mut cases = String::new();
    let mut layouts = String::new();
    let mut arities = std::collections::BTreeSet::new();
    for fa in analyses
        .iter()
        .flatten()
        .filter(|fa| default_fields(fa))
        .take(16)
    {
        let id = fa.fn_id;
        let n = fa.meta.num_params;
        arities.insert(n);
        let _ = writeln!(layouts, "        case {id}u:");
        for inst in &fa.insts {
            if let PutById { atom, ic, .. } = inst.op {
                let _ = writeln!(layouts, "            if (atom=={atom}u) return {ic}u;");
            }
        }
        layouts.push_str("            break;\n");
        let _ = writeln!(
            cases,
            "                case {id}u: numeric = argc == {n}u && target < vm->num_funcs && vm->funcs[{id}].aot_fn == {prefix}_fn_{id}; break;"
        );
    }
    if cases.is_empty() {
        return cases;
    }
    let _ = writeln!(
        out,
        "IBEX_ALWAYS_INLINE uint32_t aot_record_slot(uint64_t shape, uint32_t atom) {{
    switch ((uint32_t)(shape>>32)) {{
{layouts}    }}
    return UINT32_MAX;
}}"
    );
    // With one common arity LLVM can unroll the transition checks and
    // eliminate the temporary array without duplicating the whole helper.
    let width = if arities.len() == 1 {
        format!("{}u", arities.first().unwrap())
    } else {
        "argc".to_owned()
    };
    format!("            int numeric = 0;
            switch (target) {{
{cases}                default: break;
            }}
            if (numeric && vm->funcs[target].ics && (mode < 0 || vm->nursery_end - vm->nursery_ptr >= {width} * SIZE_BOXED_DOUBLE_CELL)) {{
                uint8_t *o = cage + (uint32_t)instance;
                uint32_t sh = rd_u32(cl+12), epoch = (vm->proto_epoch << 8) | PIC_ADD_INLINE;
                uint32_t n = 0, vals[4];
                if ((mode < 0 ? fm->ctor_inline_cap : (rd_u32(o)>>16)) >= {width}) {{
                    for (; n < {width}; ++n) {{
                        const PicEntry *e = &vm->funcs[target].ics[n].entries[0];
                        if (args[n] >= FIRST_TAG_BITS || e->shape_id != sh || e->kind_epoch != epoch ||
                            e->slot != n || !e->aux_u32) break;
                        sh = e->aux_u32;
                    }}
                }}
                if (n == {width}) {{
                    if (mode < 0) {{ *result = ((uint64_t)target<<32) | sh; return 2; }}
                    /* Zero-filled numeric records need no per-slot boxing checks. */
                    uint64_t any = 0;
                    for (n = 0; n < {width}; ++n) any |= args[n];
                    if (!any) {{
                        for (n = 0; n < {width}; ++n) vals[n] = STAG_SMI;
                    }} else for (n = 0; n < {width}; ++n) {{
                        uint64_t bits = args[n] << 1;
                        uint64_t value = !bits || bits > UINT64_C(0xffe0000000000000) ? 0 : args[n];
                        if (!try_pack_sv_fast(vm,cage,value,&vals[n])) return 0;
                    }}
                    memcpy(o + OFF_OBJ_SLOTS,vals,{width} * 4u);
                    memcpy(o + OFF_HDR_EXTRA,&sh,4);
                    *result = instance; return 2;
                }}
            }}")
}

pub(crate) fn supports_scalar(analyses: &[Option<FuncAnalysis>]) -> bool {
    analyses.iter().flatten().any(|f| forwarding(f).is_some())
        && analyses.iter().flatten().any(default_fields)
}

pub(crate) fn emit(out: &mut String, prefix: &str, analyses: &[Option<FuncAnalysis>]) -> bool {
    let mut cases = String::new();
    for fa in analyses.iter().flatten() {
        let Some((atom, ic, apply_atom, apply_ic)) = forwarding(fa) else {
            continue;
        };
        let id = fa.fn_id;
        let _=writeln!(cases,"            case {id}u: if (fm->aot_fn != {prefix}_fn_{id}) break;
                key={atom}u; slot={ic}u; apply_key={apply_atom}u; apply_slot={apply_ic}u; matched=1; break;");
    }
    if cases.is_empty() {
        return false;
    }
    let numeric = numeric_fields(out, analyses, prefix);
    if !numeric.is_empty() {
        out.push_str(
            r#"/* Only first-entry own data hits. Keep the general PIC and coercions on the fallback path. */
IBEX_ALWAYS_INLINE int aot_scalar_object(const uint8_t *cage, uint64_t value,
        const Pic4 *pic, uint64_t *result) {
    if ((value & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *o = cage + (uint32_t)value;
    const PicEntry *e=&pic->entries[0];
    if (*o != CELL_OBJECT || e->shape_id!=rd_u32(o+4)) return 0;
    uint32_t cap=rd_u32(o)>>16,slot=e->slot,sv;
    if ((e->kind_epoch&255u)==PIC_OWN_OVERFLOW) slot+=cap;
    else if ((e->kind_epoch&255u)!=PIC_OWN_INLINE || slot>=cap) return 0;
    if (!inline_read_own_sv(cage,o,cap,slot,&sv) || (sv&STAG_MASK)!=STAG_OBJECT) return 0;
    *result=PTAG_OBJECT|sv;
    return 1;
}
IBEX_ALWAYS_INLINE uint32_t aot_scalar_slot(const Pic4 *p, uint32_t shape) {
    const PicEntry *e=&p->entries[0];
    return e->shape_id==shape && (e->kind_epoch&255u)==PIC_OWN_INLINE ? e->slot : UINT32_MAX;
}
IBEX_ALWAYS_INLINE int aot_scalar_value(const uint8_t *cage, uint32_t sv, uint64_t *result, int numeric) {
    if (!numeric && (sv&STAG_MASK)==STAG_OBJECT) *result=PTAG_OBJECT|sv;
    else if ((sv&STAG_MASK)==STAG_BOXED_DOUBLE) {
        double d; memcpy(&d,cage+(sv&~STAG_MASK)+OFF_BD_VALUE,8);
        *result=f64_to_u64(d);
    } else if ((sv&STAG_MASK)==STAG_SMI) *result=f64_to_u64((double)(((int32_t)sv)>>3));
    else if (sv_is_fraction(sv)) *result=f64_to_u64(sv_fraction(sv));
    else return 0;
    return 1;
}
IBEX_ALWAYS_INLINE int aot_scalar_read(const uint8_t *cage, uint64_t value,
        const Pic4 *pic, uint64_t *result, int numeric) {
    if ((value & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *obj = cage + (uint32_t)value;
    uint64_t hdr; memcpy(&hdr,obj,8);
    const PicEntry *e=&pic->entries[0];
    if ((uint8_t)hdr != CELL_OBJECT || e->shape_id!=(hdr>>32) || (e->kind_epoch&255u)!=PIC_OWN_INLINE || e->slot>=(uint16_t)(hdr>>16)) return 0;
    uint32_t sv=rd_u32(obj+OFF_OBJ_SLOTS+4u*e->slot);
    return aot_scalar_value(cage,sv,result,numeric);
}
"#,
        );
    }
    // @ref LLP 0004#forwarding-constructors-2026-12-12 — a fresh receiver
    // has no own fields. Resolve only inherited inline methods on the hot
    // path, reloading the holder slot even when its shape is unchanged.
    out.push_str(
        r#"IBEX_ALWAYS_INLINE int aot_forward_init(const VmState *vm, const uint8_t *cage,
        uint32_t sh, uint16_t key, const Pic4 *pic, uint64_t *result) {
    uint32_t epoch = (vm->proto_epoch << 8) | PIC_PROTO_INLINE;
    uint32_t holder, slot;
    const PicEntry *e = pic->entries;
    for (; e != pic->entries + 4; ++e) {
        if (e->shape_id == sh) {
            if (e->kind_epoch != epoch) return 0;
            holder = e->aux_u32;
            slot = e->slot;
            goto read_slot;
        }
    }
    // Same two-way probe as ibex_aot_try_mega_get_key. Only a shape
    // absent from all four local entries may consult the shared cache.
    uint32_t mk = (vm->cur_module_id << 16) | key;
    const MegaGetEntry *me = vm->mega_get + (((sh * 2654435761u) ^ (mk * 40503u)) & 4094u);
    if (me->shape_id != sh || me->mod_key != mk) ++me;
    if (me->shape_id != sh || me->mod_key != mk || me->kind_epoch != epoch) return 0;
    holder = me->aux_u32;
    slot = me->slot;
read_slot:;
    uint32_t sv = rd_u32(cage + holder + OFF_OBJ_SLOTS + 4u * slot);
    if ((sv & STAG_MASK) != STAG_OBJECT) return 0;
    *result = PTAG_OBJECT | sv;
    return 1;
}
IBEX_ALWAYS_INLINE int aot_forward_apply(const VmState *vm, const uint8_t *cage,
        uint64_t init, uint16_t key, const Pic4 *pic, uint64_t *result) {
    const uint8_t *cl = cage + (uint32_t)init;
    const PicEntry *e = pic->entries;
    if (!rd_u32(cl+16) && rd_u32(cl+8) == vm->function_proto &&
        e->shape_id == SYNTH_SHAPE_FUNCTION && e->kind_epoch == ((vm->proto_epoch << 8) | PIC_PROTO_INLINE)) {
        uint32_t sv = rd_u32(cage + e->aux_u32 + OFF_OBJ_SLOTS + 4u * e->slot);
        if ((sv & STAG_MASK) != STAG_OBJECT) return 0;
        *result = PTAG_OBJECT | sv;
        return 1;
    }
    return ibex_aot_compact_get_by_id(vm,cage,init,key,pic,result) == 1;
}
"#,
    );
    let nested_cases: String = analyses
        .iter()
        .flatten()
        .filter_map(|fa| nested(fa, prefix, !numeric.is_empty()))
        .take(8)
        .collect();
    // No arguments object escapes. The target must be an ordinary fast ctor,
    // excluding wrappers and functions observing argc. The wrapper discards
    // the initializer result even when the initializer returns an object.
    // mode < 0 validates a virtual receiver, 0 creates a leaf, 1 permits nesting.
    // Mode -2 validates a nested record without allocating either object.
    // Mode 2 requires a numeric initializer on a private nursery object.
    let _=writeln!(out, "static int {prefix}_forward(VmState *vm, uint8_t *cage, uint64_t cv,
        const uint64_t *args, uint32_t argc, int mode, uint64_t *result) {{
    do {{ /* forwarding constructor */
        if ((cv & PTAG_MASK) != PTAG_OBJECT) break;
        const uint8_t *cl = cage + (uint32_t)cv;
        if (*cl != CELL_CLOSURE || rd_u32(cl+20) != vm->cur_module_id) break;
        uint32_t fid = rd_u32(cl+4);
        if (fid >= vm->num_funcs) break;
        const FuncExecMeta *fm = &vm->funcs[fid];
        uint16_t key=0, slot=0, apply_key=0, apply_slot=0;
        int matched=0;
        switch (fid) {{
{cases}            default: break;
        }}
        if (!matched || !fm->code || !fm->ics || !rd_u32(cl+12) || !rd_u32(cl+16)) break;
        uint64_t instance=0, init, apply, ignored;
        if (mode >= 0) {{
            uint32_t cap=fm->ctor_inline_cap;
            // Keep the VM default capacity constant for slot initialization.
            if (cap == 12u) {{
                if (!inline_alloc_ctor_inst(vm,cage,rd_u32(cl+12),rd_u32(cl+16),12u,&instance)) break;
            }} else if (!inline_alloc_ctor_inst(vm,cage,rd_u32(cl+12),rd_u32(cl+16),cap,&instance)) break;
        }}
        if (mode < 0 && !inline_ctor_proto(vm,cage,rd_u32(cl+16))) break;
        if (!aot_forward_init(vm,cage,rd_u32(cl+12),key,&fm->ics[slot],&init)) {{
            if (mode < 0 || ibex_aot_compact_get_by_id(vm,cage,instance,key,&fm->ics[slot],&init)!=1) break;
        }}
        if (
            (init & PTAG_MASK) == PTAG_OBJECT && cage[(uint32_t)init] == CELL_CLOSURE &&
            rd_u32(cage+(uint32_t)init+20) == vm->cur_module_id &&
            aot_forward_apply(vm,cage,init,apply_key,&fm->ics[apply_slot],&apply) &&
            (apply & PTAG_MASK) == PTAG_OBJECT && cage[(uint32_t)apply] == CELL_NATIVE_FN &&
            rd_u32(cage+(uint32_t)apply+4) == BID_FUNCTION_APPLY) {{
            uint32_t target = rd_u32(cage+(uint32_t)init+4);
{numeric}
            if (mode == -1 || mode == 2) return 0;
            if (mode >= 0 && target < vm->num_funcs && {prefix}_IS_CTOR_LEAF(target) &&
                !(vm->funcs[target].flags & FUNC_FLAG_CLASS_CTOR) &&
                {prefix}_dispatch_fast_ctor(vm,cage,target,(uint32_t)init,instance,
                    argc>0u?args[0]:ETAG_UNDEFINED,argc>1u?args[1]:ETAG_UNDEFINED,
                    argc>2u?args[2]:ETAG_UNDEFINED,argc>3u?args[3]:ETAG_UNDEFINED,&ignored)) {{
                *result = instance; return 2;
            }}
            if (!mode || target >= vm->num_funcs) break;
            const FuncExecMeta *im = &vm->funcs[target];
            if (!im->code || !im->ics) break;
            switch (target) {{
{nested_cases}            default: break;
            }}
        }}
    }} while (0);
    return 0;
}}");
    if !numeric.is_empty() {
        crate::scalar_object::factories(out, prefix, analyses);
    }
    true
}

pub(crate) fn call(out: &mut String, prefix: &str) {
    let _=writeln!(out, "        if (vm->fuel_remaining_u64 == UINT64_MAX && vm->fuel_budget_left > 2u &&
            vm->aot_depth < 63u && vm->frames_end - fp > 2 &&
            (size_t)(vm->reg_stack_end - (fp->regs + fp->num_regs)) >= 48u && !vm->gc_stress) {{
            int nested = vm->fuel_budget_left > 4u && vm->aot_depth < 61u &&
                vm->frames_end - fp > 4 && (size_t)(vm->reg_stack_end - (fp->regs + fp->num_regs)) >= 96u;
            int cost = {prefix}_forward(vm,cage,cv,args,argc,nested,out_ret);
            if (cost) {{ vm->fuel_budget_left -= (uint32_t)cost; return DISPATCH_OK; }}
            vm->nursery_ptr = np0;
        }}");
}
