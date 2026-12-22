//! @ref LLP 0037.000#77 — inline a record builder without unpacking its data fields.
use crate::analyze::{DecodedOp::*, FuncAnalysis, Start};
use crate::emit::EmitCtx;
use crate::{IcFeedbackKind, PgoFeedback, PreparedModule};
use std::collections::BTreeSet;
use std::fmt::Write;

#[derive(Clone, Copy)]
enum Source {
    Arg(u8),
    Read(usize),
}

struct Builder {
    objects: BTreeSet<u8>,
    reads: Vec<(u8, u8)>,
    fields: Vec<Source>,
    template: u16,
}

// Each parameter is immutable. Track individual definitions because a
// temporary is often recycled for successive literal fields. A discarded
// read still has to prove it couldn't call a getter.
fn analyze(f: &FuncAnalysis, argc: u8, profile: &PgoFeedback) -> Option<Builder> {
    if f.start != Start::Entry
        || f.meta.num_params != u16::from(argc)
        || f.meta.flags & !(ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE)
            != 0
        || !f.handlers.is_empty()
        || f.has_loops
        || f.insts.len() > 64
        || !crate::emit::loop_fast::distinct_sites(f)
    {
        return None;
    }
    let (last, body) = f.insts.split_last()?;
    let Ret(result) = last.op else {
        return None;
    };
    let mut sources = [None; 256];
    for arg in 0..argc {
        sources[arg as usize] = Some(Source::Arg(arg));
    }
    let mut template = None;
    let mut fields = Vec::new();
    let mut objects = BTreeSet::new();
    let mut reads = Vec::new();
    for op in body.iter().map(|inst| inst.op) {
        match op {
            RequireObject { src } if src < argc => {
                objects.insert(src);
            }
            GetById { dst, obj, ic, .. } if obj < argc && dst >= argc && dst != result => {
                if profile.ic_kind(f.fn_id, ic)? != IcFeedbackKind::MonoOwnInline {
                    return None;
                }
                objects.insert(obj);
                sources[dst as usize] = Some(Source::Read(reads.len()));
                reads.push((obj, ic));
            }
            NewObjectWithBuffer { dst, tid }
                if dst == result && dst >= argc && template.is_none() =>
            {
                template = Some(tid);
            }
            PutOwnBySlot { obj, slot, val }
                if obj == result && template.is_some() && usize::from(slot) == fields.len() =>
            {
                fields.push(sources[val as usize]?);
            }
            _ => return None,
        }
    }
    let template = template?;
    (reads.len() >= 2 && (4..=32).contains(&fields.len())).then_some(Builder {
        objects,
        reads,
        fields,
        template,
    })
}

pub(super) fn emit(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    module: &PreparedModule<'_>,
    index: usize,
) -> Option<usize> {
    let f = ctx.fa;
    let call = &f.insts[index];
    let Call { dst, base, argc } = call.op else {
        return None;
    };
    if ctx.frame_backed || !f.needs_budget || f.start != Start::Entry || !(4..=16).contains(&argc) {
        return None;
    }
    let next = f.insts.get(index + 1)?.pc;
    let args = base.checked_add(2)?;
    args.checked_add(argc - 1)?;
    let profile = ctx.feedback?;
    let id = profile.mono_callee(f.fn_id, call.pc, call.len)?;
    if !module.compiled_fns.contains(&id) {
        return None;
    }
    let callee = module.analyses.get(id as usize)?.as_ref()?;
    let Builder {
        objects,
        reads,
        fields,
        template,
    } = analyze(callee, argc, profile)?;
    let prefix = ctx.prefix;
    let slots = callee.meta.num_regs.max(u16::from(argc));
    let count = fields.len();
    writeln!(
        out,
        "    do {{ /* packed builder */
        if (budget<=1u || vm->gc_stress || vm->aot_depth>=IBEX_AOT_MAX_DEPTH ||
            fp+1>=vm->frames_end || vm->reg_stack_end-(fp->regs+fp->num_regs)<{slots}u) break;
        const FuncExecMeta *child=&vm->funcs[{id}u];
        if ((r{base}&PTAG_MASK)!=PTAG_OBJECT || cage[(uint32_t)r{base}]!=CELL_CLOSURE ||
            rd_u32(cage+(uint32_t)r{base}+OFF_HDR_EXTRA)!={id}u ||
            rd_u32(cage+(uint32_t)r{base}+OFF_CL_MOD_ID)!=vm->cur_module_id ||
            !child->code || child->aot_fn!={prefix}_fn_{id}) break;
        uint32_t fields[{count}]; uint64_t built;"
    )
    .unwrap();
    for a in objects {
        let r = args + a;
        writeln!(
            out,
            "        if ((r{r}&PTAG_MASK)!=PTAG_OBJECT || cage[(uint32_t)r{r}]!=CELL_OBJECT) break;
        const uint8_t *obj{a}=cage+(uint32_t)r{r};
        uint32_t shape{a}=rd_u32(obj{a}+OFF_HDR_EXTRA), cap{a}=rd_u32(obj{a})>>16;
        if (!shape{a} || !cap{a}) break;"
        )
        .unwrap();
    }
    // No effect can invalidate a receiver between these proofs and the
    // copy. Never share mutable numeric storage between the two records.
    for (i, (a, ic)) in reads.into_iter().enumerate() {
        writeln!(out,"        const PicEntry *e{i}=child->ics[{ic}].entries;
        if (e{i}->shape_id!=shape{a} || (e{i}->kind_epoch&255u)!=PIC_OWN_INLINE || e{i}->slot>=cap{a}) break;
        uint32_t v{i}=rd_u32(obj{a}+OFF_OBJ_SLOTS+4u*e{i}->slot);
        if (v{i}==SV_EMPTY || (v{i}&STAG_MASK)==STAG_BOXED_DOUBLE) break;").unwrap();
    }
    for (i, field) in fields.into_iter().enumerate() {
        match field {
            Source::Arg(a) => writeln!(
                out,
                "        if (!pack_sv_noalloc(r{},&fields[{i}])) break;",
                args + a
            ),
            Source::Read(j) => writeln!(out, "        fields[{i}]=v{j};"),
        }
        .unwrap();
    }
    writeln!(out,"        if (!inline_new_object_buf_prefix(vm,cage,{template}u,fields,{count}u,&built)) break;
        r{dst}=built; --budget;").unwrap();
    ctx.reset_after_region(out);
    writeln!(out, "        goto literal_end_{next};\n    }} while (0);").unwrap();
    Some(index + 1)
}
