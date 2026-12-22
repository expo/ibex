//! @ref LLP 0031.018#indexed-collection-methods — guarded indexed calls
use super::*;
use crate::emit::EmitCtx;

// A read miss discards local fuel. A writer must prove the whole call
// before its first store. Neither path can allocate or invoke user code.
pub(crate) fn entry(
    out: &mut String,
    helpers: &mut String,
    module: &PreparedModule<'_>,
    caller: &EmitCtx<'_>,
    id: u32,
    site: (usize, u8, u8, u8),
) -> Option<()> {
    let (pc, dst, base, argc) = site;
    // Do not duplicate an entire loop at every call site in a large caller.
    if helpers.len() > 32768 || caller.hints.selective_mode {
        return None;
    }
    let prefix = caller.prefix;
    let fa = module.analyses.get(id as usize)?.as_ref()?;
    if !module.compiled_fns.contains(&id)
        || !fa.has_loops
        || !eligible(fa)
        || !distinct_sites(fa)
        || fa.meta.num_params != u16::from(argc)
        || fa.meta.num_regs < u16::from(argc)
        || !(2..=4).contains(&argc)
        || fa.meta.num_upvalues != 0
        || fa.meta.num_regs > 32
        || fa.insts.len() > 64
        || fa
            .insts
            .iter()
            .any(|i| op_use_def(i.op, fa.meta.num_regs).1.contains(0))
    {
        return None;
    }
    let ctx = Context {
        module,
        view: &module.view,
        fa,
        prefix,
    };
    let mut edges = fa.insts.iter().filter_map(|i| match i.op {
        JLess { target, .. } if target < i.pc => Some((target, i.pc)),
        _ => None,
    });
    let (top, back) = edges.next()?;
    if edges.next().is_some() {
        return None;
    }
    let index = *fa.pc_to_idx.get(&top)?;
    let writer = indexed_call_loop::write_entry(&ctx, index);
    let kind = if writer.is_some() { "write" } else { "read" };
    let name = format!("{prefix}_{kind}_{}_{}", caller.fa.fn_id, pc);
    let mut h = format!(
        "static inline int {name}(VmState *vm, CallFrame *fp, uint8_t *cage, uint64_t cv, uint32_t *fuel, uint64_t *result"
    );
    for i in 0..argc {
        write!(h, ", uint64_t r{i}").ok()?;
    }
    writeln!(
        h,
        ") {{
    if (*fuel <= 1u || vm->gc_stress || vm->status != DISPATCH_OK ||
        (cv & PTAG_MASK) != PTAG_OBJECT || cage[(uint32_t)cv] != CELL_CLOSURE ||
        rd_u32(cage+(uint32_t)cv+OFF_CL_MOD_ID) != vm->cur_module_id ||
        rd_u32(cage+(uint32_t)cv+OFF_HDR_EXTRA) != {id}u ||
        vm->funcs[{id}].aot_fn != {prefix}_fn_{id} || !vm->funcs[{id}].code ||
        fp+1 >= vm->frames_end || vm->aot_depth >= IBEX_AOT_MAX_DEPTH ||
        vm->reg_stack_end - (fp->regs + fp->num_regs) < {}) return 0;
    uint32_t budget = *fuel - 1u;",
        fa.meta.num_regs
    )
    .ok()?;
    if let Some(writer) = writer {
        h.push_str(&writer);
    } else {
        read_entry(&mut h, &ctx, index, back)?;
    }
    h.push_str("    return 0;\n}\n");
    helpers.push_str(&h);
    write!(out, "    if (!{name}(vm,fp,cage,r{base},&budget,&r{dst}").ok()?;
    for i in 0..argc {
        write!(out, ",r{}", u16::from(base) + 2 + u16::from(i)).ok()?;
    }
    out.push_str(")) {\n");
    Some(())
}

fn read_entry(h: &mut String, ctx: &Context<'_>, index: usize, back: usize) -> Option<()> {
    let fa = ctx.fa;
    let id = fa.fn_id;
    let prefix = ctx.prefix;
    let top = fa.insts[index].pc;
    let argc = fa.meta.num_params;
    let chunk = indexed_call_loop::build(ctx, index, true)?;
    if !fa.needs_ics || chunk.misses != [back] {
        return None;
    }
    writeln!(
        h,
        "    Pic4 *ics = vm->funcs[{id}].ics;
    uint8_t *data; uint32_t len; uint16_t kind;
    if (!ics || !{prefix}_ta_hoist_resolve(vm,cage,r0,0,&data,&len,&kind) || kind != 8u) return 0;",
    )
    .ok()?;
    for i in argc..fa.meta.num_regs {
        writeln!(h, "    uint64_t r{i} = ETAG_UNDEFINED;").ok()?;
    }
    for inst in &fa.insts {
        let pos = inst.pc;
        if pos == top {
            writeln!(
                h,
                "read_loop: ;\n{}\n    return 0;",
                chunk.code
            )
            .ok()?;
        }
        if (top..back).contains(&pos) {
            continue;
        }
        if pos == back {
            writeln!(h, "ordinary_{back}: ;").ok()?;
        }
        if fa.cfg_label_pcs.contains(&pos) {
            writeln!(h, "read_{pos}: ;").ok()?;
        }
        let jump =
            |target: usize| (target > pos && !(top..back).contains(&target)).then_some(target);
        let line = match inst.op {
            LoadZero(d) => format!("r{d} = f64_to_u64(0);"),
            LoadI8 { dst, imm } => format!("r{dst} = f64_to_u64({imm});"),
            Mov { dst, src } => format!("r{dst} = r{src};"),
            GetByIdx { obj: 0, idx, dst } => format!(
                "if (len <= {idx}u) return 0;\n    {{ double v; memcpy(&v, data + 8u*(size_t){idx}, 8); r{dst} = f64_to_u64(v); }}"
            ),
            Ge { a, b, dst } | Gt { a, b, dst } | Sub { a, b, dst } => {
                let op = match inst.op {
                    Ge { .. } => ">=",
                    Gt { .. } => ">",
                    _ => "-",
                };
                let expr = format!("u64_to_f64(r{a}) {op} u64_to_f64(r{b})");
                let bits = if op == "-" {
                    format!("f64_to_u64({expr})")
                } else {
                    format!("ETAG_BOOL | (uint32_t)({expr})")
                };
                format!(
                    "if (r{a} >= FIRST_TAG_BITS || r{b} >= FIRST_TAG_BITS) return 0;\n    r{dst} = {bits};"
                )
            }
            JStrictEqI8 { a, imm, target } => format!(
                "if (r{a} < FIRST_TAG_BITS && u64_to_f64(r{a}) == ({imm})) goto read_{};",
                jump(target)?
            ),
            JTrue { cond, target } | JFalse { cond, target } => {
                let pred = if matches!(inst.op, JTrue { .. }) {
                    ""
                } else {
                    "!"
                };
                format!(
                    "if ({pred}inline_truthy(vm, cage, r{cond})) goto read_{};",
                    jump(target)?
                )
            }
            JLess { a, b, target } => {
                // Charge the first taken backedge here. The chunk accounts
                // for subsequent calls and backedges until the exit test.
                let then = if pos == back {
                    "{ if (--budget == 0) return 0; goto read_loop; }".to_owned()
                } else {
                    format!("goto read_{};", jump(target)?)
                };
                format!(
                    "if (r{a} >= FIRST_TAG_BITS || r{b} >= FIRST_TAG_BITS) return 0;\n    if (u64_to_f64(r{a}) < u64_to_f64(r{b})) {then}"
                )
            }
            Jmp { target } => format!("goto read_{};", jump(target)?),
            Ret(r) => format!("*result = r{r}; *fuel = budget; return 1;"),
            _ => return None,
        };
        writeln!(h, "    {line}").ok()?;
    }
    Some(())
}
