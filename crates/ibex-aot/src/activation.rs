//! @ref LLP 0037.000#93 — reuse checked method layouts across effectful calls.
//!
//! A miss runs the original bytecode sequence. A hit performs all visible
//! stores and re-enters ordinary generated code just after the last operation.
mod strings;

use crate::PreparedModule;
use crate::analyze::{DecodedOp::*, FuncAnalysis, Start};
use crate::emit::EmitCtx;
use crate::fast_leaf::region::Site;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

pub(crate) fn index_getter(f: &FuncAnalysis) -> bool {
    let [load, field, one, add, ret] = &f.insts[..] else {
        return false;
    };
    let LoadThis(this) = load.op else {
        return false;
    };
    let GetById {
        obj, dst, ic: 0, ..
    } = field.op
    else {
        return false;
    };
    let LoadI8 { dst: unit, imm: 1 } = one.op else {
        return false;
    };
    let Add { dst: result, a, b } = add.op else {
        return false;
    };
    f.start == Start::Entry
        && f.handlers.is_empty()
        && f.meta.num_params == 0
        && f.meta.flags & !(ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE)
            == 0
        && this == obj
        && dst != unit
        && a == dst
        && b == unit
        && matches!(ret.op, Ret(r) if r == result)
}

// Recognize a taken backedge from 0 < length to an indexed method.
// Both temporaries have to die before its continuation.
fn index_edge(f: &FuncAnalysis, at: usize, obj: u8) -> Option<usize> {
    let target = f.insts[at].pc;
    let next = at + 1;
    f.insts
        .get(next..)?
        .windows(3)
        .position(|w| {
            let GetLength { obj: from, dst } = w[0].op else {
                return false;
            };
            let LoadZero(z) = w[1].op else { return false };
            let JLess { a, b, target: jump } = w[2].op else {
                return false;
            };
            jump == target
                && from == obj
                && a == z
                && b == dst
                && z != dst
                && ![z, dst].contains(&obj)
                && !f.live_after[at].contains(z)
                && !f.live_after[at].contains(dst)
        })
        .map(|i| next + i)
}

#[derive(Default)]
pub(crate) struct Plan {
    branches: BTreeMap<usize, String>,
    resumes: BTreeSet<usize>,
}

struct Span {
    from: usize,
    end: usize,
    dst: u8,
    op: &'static str,
    ticks: u32,
    extra: String,
}

impl Plan {
    pub(crate) fn resume(&self, out: &mut String, index: usize) {
        if self.resumes.contains(&index) {
            writeln!(out, "after_act_{index}: ;").unwrap();
        }
    }

    pub(crate) fn emit(&self, out: &mut String, index: usize) {
        if let Some(code) = self.branches.get(&index) {
            out.push_str(code);
        }
    }
}

pub(crate) fn plan(
    out: &mut String,
    helpers: &mut String,
    ctx: &EmitCtx<'_>,
    module: Option<&PreparedModule<'_>>,
) -> Plan {
    if ctx.has_frame_slots {
        let strings = strings::plan(helpers, ctx);
        if ctx.frame_backed || !strings.branches.is_empty() {
            return strings;
        }
    }
    let mut plan = Plan::default();
    let f = ctx.fa;
    let (Some(m), Some(fb)) = (module, ctx.feedback) else {
        return plan;
    };
    if !f.has_loops
        || f.start != Start::Entry
        || f.meta.flags & (ibex_bc::FUNC_FLAG_ASYNC | ibex_bc::FUNC_FLAG_GENERATOR) != 0
        || !f.handlers.is_empty()
        || !crate::emit::loop_fast::distinct_sites(f)
    {
        return plan;
    }
    let prefix = ctx.prefix;
    let mut getter = None;
    for (i, inst) in f.insts.iter().enumerate() {
        if plan.branches.len() >= 3 {
            break;
        }
        let CallProp0 { dst, obj, ic, .. } = inst.op else {
            continue;
        };
        let Some(&(kid, hits)) = fb
            .mono_calls
            .get(&(f.fn_id, (inst.pc + inst.len - 1) as u32))
        else {
            continue;
        };
        if hits < m.regions.min_site_hits
            || !m.compiled_fns.contains(&kid)
            || ctx.lazy.contains_key(&obj)
        {
            continue;
        }
        let Some(child) = m.analyses[kid as usize].as_ref() else {
            continue;
        };
        let Some(next) = f.insts.get(i + 1) else {
            continue;
        };
        let site = m.regions.at(f.fn_id, inst.pc);
        let span = if matches!(site, Some(Site::Method { memo: true, .. })) {
            Span {
                from: i,
                end: i + 1,
                dst,
                op: "Advance",
                ticks: 2,
                extra: String::new(),
            }
        } else if matches!(site, Some(Site::Method { .. })) && child.meta.num_ics == 1 {
            let GetById {
                dst: read,
                obj: from,
                ic: field,
                ..
            } = next.op
            else {
                continue;
            };
            if from != obj || dst == obj || f.live_after[i].contains(dst) || i + 2 >= f.insts.len()
            {
                continue;
            }
            Span {
                from: i,
                end: i + 2,
                dst: read,
                op: "Reset",
                ticks: 1,
                extra: format!(",ics+{field}"),
            }
        } else if child.meta.num_ics == 2
            && child.meta.num_params == 0
            && child.insts.len() == 5
            && matches!(child.insts[3].op, GetByVal { .. })
        {
            let Some(from) = index_edge(f, i, obj) else {
                continue;
            };
            let accept = getter.get_or_insert_with(|| {
                let mut code = String::new();
                for g in m
                    .analyses
                    .iter()
                    .flatten()
                    .filter(|g| m.compiled_fns.contains(&g.fn_id) && index_getter(g))
                {
                    let id = g.fn_id;
                    writeln!(
                        code,
                        "    case {id}u: return vm->funcs[{id}].aot_fn=={prefix}_fn_{id};"
                    )
                    .unwrap();
                }
                if code.is_empty() {
                    return None;
                }
                let name = format!("{prefix}_act_getter_{}", f.fn_id);
                writeln!(
                    helpers,
                    "static int {name}(const VmState *vm, uint32_t id) {{
    switch(id) {{
{code}    default: return 0;
    }}
}}"
                )
                .unwrap();
                Some(name)
            });
            let Some(accept) = accept else { continue };
            Span {
                from,
                end: i + 1,
                dst,
                op: "Index",
                ticks: 3,
                extra: format!(",{accept}"),
            }
        } else {
            continue;
        };
        let Span {
            from,
            end,
            dst,
            op,
            ticks,
            extra,
        } = span;
        if plan.branches.is_empty() {
            helpers.push_str(include_str!("dense.c"));
            helpers.push_str(include_str!("activation.c"));
        }
        let lower = op.to_ascii_lowercase();
        writeln!(out, "    Act{op} act_{i} = {{0}};").unwrap();
        let mut code = format!(
            "    {{ uint64_t result;
    if (budget>{ticks}u && vm->funcs[{kid}].aot_fn=={prefix}_fn_{kid} &&
        act_{lower}(vm,fp,r{obj},ics+{ic},{kid}u,&act_{i},&result{extra})) {{
        r{dst}=result; budget-={ticks}u;
"
        );
        ctx.reset_after_region(&mut code);
        writeln!(
            code,
            "        goto after_act_{end};
    }} }}"
        )
        .unwrap();
        plan.branches.insert(from, code);
        plan.resumes.insert(end);
    }
    plan
}
