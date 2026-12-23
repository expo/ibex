//! @ref LLP 0037.000#113 — start after the published iterator key and
//! advance past exactly one logical guest call on success.
use super::{
    GUARDS,
    iterator::{Reuse, plan},
};
use crate::analyze::Start;
use crate::emit::EmitCtx;
use std::{collections::BTreeMap, fmt::Write};

pub(crate) struct Steps {
    // IterNext byte offset -> first uncompiled byte offset.
    joins: BTreeMap<usize, usize>,
}

impl Steps {
    pub(crate) fn plan(
        ctx: &EmitCtx<'_>,
        helpers: &mut String,
        graph: &crate::program::Program,
    ) -> Option<Self> {
        use crate::program::Predictions;
        let f = ctx.fa;
        let owner = f.fn_id;
        let p = ctx.prefix;
        if !f.has_loops
            || !f.needs_budget
            || f.start != Start::Entry
            || owner == ctx.view.header.entry_func
            || !ctx.hints.compiled_fns.contains(&owner)
        {
            return None;
        }
        let selected = |id| ctx.hints.compiled_fns.contains(&id);
        let policy = std::env::var("IBEX_AOT_IBEX4_STEP");
        let (reuse, audit) = match policy.as_deref() {
            Ok("check-keys") => (Reuse::Keys, true),
            Ok("keys") => (Reuse::Keys, false),
            Ok("methods") => (Reuse::Methods, false),
            _ => (Reuse::None, false),
        };
        let calls = ctx
            .feedback
            .map_or(Predictions::Static(graph), Predictions::Observed);
        let plans = plan(ctx.view, owner, selected, calls, reuse).ok()?;
        if plans.is_empty() {
            return None;
        }
        let mut joins = BTreeMap::new();
        helpers.push_str("\n#ifndef IBEX_LINKED_STEPS\n#define IBEX_LINKED_STEPS\n");
        helpers.push_str(GUARDS);
        crate::paths::map_methods(helpers);
        if reuse == Reuse::Keys {
            if audit {
                helpers.push_str("#define IB4_KEY_AUDIT 1\n");
            }
            helpers.push_str(include_str!("map_key.c"));
            helpers.push_str("\n#undef IB4_KEY_AUDIT\n");
        }
        helpers.push_str("\n#endif\n#define TRY(x) do { if (__builtin_expect(!(x),0)) return 0; } while(0)\n#define COUNT(x) ((void)0)\n");
        for step in plans {
            let pc = step.pc;
            let target = pc + step.delta;
            joins.insert(pc, target);
            let code = step.body(&format!("{p}_fn_{}", step.id));
            writeln!(
                helpers,
                r#"
static inline uint32_t ib4_next_{owner}_{pc}(VmState *vm, CallFrame *fp, uint64_t *r) {{
    TRY(fp->mod_id==vm->cur_module_id && fp->fn_id=={owner}u && {owner}u<vm->num_funcs &&
        vm->funcs[{owner}].aot_fn=={p}_fn_{owner});
    {code}
}}"#
            )
            .unwrap();
        }
        helpers.push_str("\n#undef TRY\n#undef COUNT\n");
        Some(Self { joins })
    }

    pub(crate) fn label(&self, out: &mut String, pc: usize) {
        if self.joins.values().any(|&exit| exit == pc) {
            writeln!(out, "ib4_after_next_{pc}: ;").unwrap();
        }
    }

    pub(crate) fn after(&self, out: &mut String, ctx: &EmitCtx<'_>, i: usize) {
        let f = ctx.fa;
        let pc = f.insts[i].pc;
        let Some(&target) = self.joins.get(&pc) else {
            return;
        };
        let join = f.pc_to_idx[&target];
        out.push_str("    if (budget>1u) {\n");
        if ctx.frame_backed {
            out.push_str("        uint64_t *window=fp->regs;\n");
        } else {
            // No guest call or safepoint. Only the non-exhausted successor
            // can reach this point. Its live set includes the new key.
            out.push_str(&crate::lazy_captures::decode(
                ctx.fa,
                ctx.lazy,
                &f.insts[i + 1..join],
            ));
            write!(out, "        uint64_t window[{}]={{", f.meta.num_regs).unwrap();
            for reg in f.live_in[i + 1].iter().chain(
                ctx.lazy
                    .keys()
                    .copied()
                    .filter(|&r| !f.live_in[i + 1].contains(r)),
            ) {
                write!(out, "[{reg}]=r{reg},").unwrap();
            }
            out.push_str("};\n");
        }
        writeln!(
            out,
            "        if (ib4_next_{}_{pc}(vm,fp,window)) {{\n            --budget;",
            f.fn_id
        )
        .unwrap();
        if !ctx.frame_backed {
            for reg in f.live_in[join].iter() {
                writeln!(out, "            r{reg}=window[{reg}];").unwrap();
            }
        }
        ctx.reset_after_region(out);
        writeln!(
            out,
            "            goto ib4_after_next_{target};\n        }}\n    }}"
        )
        .unwrap();
    }
}
