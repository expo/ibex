//! @ref LLP 0037.000#107 — rank interpreter backedges by work at risk.
//! A count grants no permission to lower a block, jump or child call.
use super::*;
use std::collections::BTreeSet;

use turns::{Candidate, LIMIT, OBSERVE, live, parse, prelude};

pub(super) fn single(hash: &str, len: usize, fa: &FuncAnalysis, start: usize) -> String {
    let (regs, n) = live(fa, start);
    format!(
        "{}\nstatic uint32_t turn(VmState *vm,CallFrame *fp,uint32_t budget) {{
            static unsigned count;
            if (count < SAMPLE_AT && ++count == SAMPLE_AT) collect(vm,fp,HEADER,{regs},{n});
            return budget;
        }}\n",
        prelude(hash, len)
    )
}

pub(super) fn train(view: &ModuleView<'_>, report: &mut Report, hash: &str) -> Result<String> {
    let mut rows = BTreeMap::new();
    let mut source = prelude(hash, view.bytes.len());
    for r in report
        .functions
        .iter_mut()
        .filter(|r| r.selected && r.emitted == Some(true))
    {
        let id = r.fn_id;
        let Ok(fa) = analyze(view, id) else { continue };
        let headers: BTreeSet<_> = fa
            .insts
            .iter()
            .filter_map(|i| match i.op {
                Op::Jmp { target } | Op::Jmp32 { target } if target < i.pc => Some(target),
                _ => None,
            })
            .collect();
        if headers.is_empty() {
            continue;
        }
        source += &entry_decl(id);
        for pc in headers {
            let (regs, n) = live(&fa, fa.pc_to_idx[&pc]);
            rows.insert(
                (id, pc),
                format!("{{{id},{pc},ibex_ssa_fn_{id},{regs},{n},0}},\n"),
            );
            if rows.len() > LIMIT {
                return Err("too many training sites".into());
            }
            r.native_regions.push(Loop {
                pc,
                kind: "typed_turn_sample",
            });
        }
    }
    if rows.is_empty() {
        return Err("no candidate loop in selected SSA bodies".into());
    }
    let sites = rows.into_values().collect::<String>();
    source += &OBSERVE.replace("/* SITES */", &sites);
    Ok(source)
}

pub(super) fn choose(
    view: &ModuleView<'_>,
    report: &mut Report,
    text: &str,
    hash: &str,
) -> Result<String> {
    let mut choices = Vec::new();
    for Candidate {
        at: (id, pc),
        hits,
        hints,
    } in parse(text, hash)?
    {
        match region(view, report, id, pc, Some(hints), hash) {
            Ok((code, span)) => {
                let score = u128::from(hits) * span as u128;
                choices.push((std::cmp::Reverse(score), id, pc, hits, code));
            }
            Err(reason) => eprintln!("turn rejected {id}:{pc} hits={hits} {reason}"),
        }
    }
    choices.sort_unstable_by_key(|&(score, id, pc, ..)| (score, id, pc));
    for (i, (score, id, pc, hits, _)) in choices.iter().enumerate() {
        eprintln!("turn rank={i} {id}:{pc} hits={hits} work={}", score.0);
    }
    let rank = super::rank()?;
    let (_, id, pc, _, code) = choices
        .into_iter()
        .nth(rank)
        .ok_or("no checked turn at requested rank")?;
    report.functions[id as usize].native_regions.push(Loop {
        pc,
        kind: "checked_typed_turn",
    });
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bind_counts_to_a_single_complete_run() {
        let run = "ibex-turn-auto x\nibex-turn x 1:3\nibex-turn 1 r 9 V5\nibex-turn end\nibex-turn-hits 1:3 64\nibex-turn-done x\n";
        let found = parse(run, "x").unwrap();
        assert_eq!(found[0].at, (1, 3));
        assert_eq!(found[0].hits, 64);
        assert!(parse(run, "y").is_err());
        for invalid in [
            run.repeat(2),
            run.replace("64", "63"),
            run.replace("64", "64\nibex-turn-hits 1:3 66"),
            run.replace("done x", "done y"),
            run.replace("end\n", ""),
            run.replace("hits 1:3", "hits 2:3"),
        ] {
            assert!(parse(&invalid, "x").is_err());
        }
    }
}
