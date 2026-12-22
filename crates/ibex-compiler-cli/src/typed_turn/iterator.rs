//! @ref LLP 0037.000#113 — compile a forward prefix after an observable iterator
//! step. All speculative registers, including the inlined activation, are local.
//! No operation before publication may allocate, observe the frame or call JS.
use super::*;

pub(super) fn choose(view: &ModuleView<'_>, report: &mut Report, text: &str) -> Result<String> {
    let fb = ibex_aot::parse_pgo_feedback(text)?;
    if fb.module_hash == 0 || !fb.matches_hash(ibex_vm::aot_rt::fnv1a64(view.bytes)) {
        return Err("iterator feedback is for a different IBC image".into());
    }
    let mut choices = Vec::new();
    let selected = |id: u32| {
        report
            .functions
            .get(id as usize)
            .is_some_and(|f| f.selected && f.emitted == Some(true))
    };
    for id in 0..view.header.num_functions {
        for step in ibex_aot::linked::iterator::candidates(view, id, selected, &fb)? {
            choices.push((std::cmp::Reverse(step.hits), id, step.pc, step));
        }
    }
    choices.sort_unstable_by_key(|s| (s.0, s.1, s.2));
    for (i, (hits, id, pc, _)) in choices.iter().enumerate() {
        eprintln!("iterator rank={i} {id}:{pc} hits={}", hits.0);
    }
    let (_, id, pc, body) = choices
        .into_iter()
        .nth(super::rank()?)
        .ok_or("no checked iterator at requested rank")?;
    report.functions[id as usize].native_regions.push(Loop {
        pc,
        kind: "checked_iterator_prefix",
    });
    let size = view.bytes.len();
    let decl = entry_decl(body.id);
    let body = body.body(&format!("ibex_ssa_fn_{}", body.id));
    Ok(format!(
        r#"
#include "dispatch_map_method.h"
{decl}
static uint32_t step(VmState *vm, CallFrame *fp) {{
    COUNT(starts);
    TRY(!vm->gc_stress && ibex_turn_matches(vm,ibex_ssa_ibc,{size}u,{id}u));
    uint64_t *r=fp->regs;
    {body}
}}
__attribute__((used)) const struct IbexTurn ibex_aot_turn={{.id={id}u,.pc={pc}u,.entry=NULL,.step=step}};
"#
    ))
}
