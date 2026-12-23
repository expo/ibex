//! @ref LLP 0037.000#107 — select by covered work, independently of app names.
//! Only the verified module supplies register sets, backedges and code.
use super::*;
use crate::analyze::{RegSet, Start};
use crate::emit::EmitCtx;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fmt::Write, io::Read};

struct Region {
    live: RegSet,
    code: Option<String>,
    exits: BTreeSet<usize>,
}
pub(crate) struct Plan {
    hash: String,
    train: bool,
    policy: Policy,
    log: Option<u8>,
    trace: bool,
    regions: BTreeMap<Site, Region>,
    labels: BTreeSet<Site>,
}

impl Plan {
    pub(crate) fn new(
        view: &ModuleView<'_>,
        compiled: &BTreeSet<u32>,
        paths: &crate::paths::Plan,
    ) -> Result<Self> {
        let graph = &paths.graph;
        let hash = format!("{:x}", Sha256::digest(view.bytes));
        let mode = std::env::var_os("IBEX_AOT_IBEX4_TURNS")
            .ok_or("turns needs IBEX_AOT_IBEX4_TURNS=train, static or a profile path")?;
        let train = mode == "train";
        // @ref LLP 0037.000.000#3 — a conditional backedge can carry a typed
        // call too. The body verifies the actual condition and every exit.
        let policy = Policy::configured()?;
        let conditional = policy >= Policy::Branches;
        // @ref LLP 0037.000#186 — only the root can have handlers. An
        // unhandled operation recovers at its original loop header.
        let analyze = |view, id| {
            super::super::analyze_region(view, id, conditional, policy >= Policy::Buffers)
        };
        let backedge = |op: Op| match op {
            Op::Jmp { target } | Op::Jmp32 { target } => Some(target),
            _ if conditional => op.jump_target(),
            _ => None,
        };
        let mut regions = BTreeMap::new();
        let trace = std::env::var_os("IBEX_AOT_TURN_TRACE").is_some();
        let log = std::env::var("IBEX_AOT_TURN_LOG")
            .ok()
            .map(|n| n.parse::<u8>().map_err(|_| "invalid undo capacity"))
            .transpose()?;
        let maximum = if policy >= Policy::Buffers { 32 } else { 8 };
        let limit = std::env::var("IBEX_AOT_TURN_LIMIT")
            .ok()
            .map(|n| {
                n.parse::<usize>()
                    .ok()
                    .filter(|k| (1..=maximum).contains(k))
                    .ok_or_else(|| format!("expected 1..{maximum} turn sites"))
            })
            .transpose()?
            .unwrap_or(8);
        if train {
            for &id in compiled {
                if id == view.header.entry_func {
                    continue;
                }
                let Ok(f) = analyze(view, id) else { continue };
                for (end, inst) in f.insts.iter().enumerate() {
                    let Some(target) = backedge(inst.op) else {
                        continue;
                    };
                    let start = f.pc_to_idx[&target];
                    if start < end && f.start == Start::Entry && f.needs_budget {
                        regions.insert(
                            (id, target),
                            Region {
                                live: f.live_in[start],
                                code: None,
                                exits: BTreeSet::new(),
                            },
                        );
                        if regions.len() > LIMIT {
                            return Err("too many training sites".into());
                        }
                    }
                }
            }
        } else {
            let inferred = mode == "static";
            let mut choices = Vec::new();
            if inferred {
                if policy < Policy::Doubles {
                    return Err("static turns need double or signed branches".into());
                }
                if let Some(types) = &paths.types {
                    let mut budget = crate::program::kinds::Budget::default();
                    for &id in compiled {
                        if id == view.header.entry_func || !graph.bodies[id as usize].has_loops {
                            continue;
                        }
                        let Ok(f) = analyze(view, id) else { continue };
                        if f.start != Start::Entry || !f.needs_budget {
                            continue;
                        }
                        let mut ends = BTreeMap::new();
                        for (end, i) in f.insts.iter().enumerate() {
                            if let Some(pc) = backedge(i.op).filter(|&t| t < i.pc) {
                                ends.insert(pc, end);
                            }
                        }
                        for (pc, end) in ends {
                            let start = f.pc_to_idx[&pc];
                            if let Some((cost, hints)) =
                                types.region(graph, &f, start, end, &mut budget)
                            {
                                choices.push((std::cmp::Reverse(cost), id, pc, start, end, hints));
                            }
                            if choices.len() >= 256 {
                                break;
                            }
                        }
                        if choices.len() >= 256 {
                            break;
                        }
                    }
                }
            } else {
                const BYTES: u64 = 32 << 20;
                let mut text = String::new();
                std::fs::File::open(mode)
                    .and_then(|f| f.take(BYTES + 1).read_to_string(&mut text))
                    .map_err(|e| e.to_string())?;
                if text.len() > BYTES as usize {
                    return Err("oversized turn profile".into());
                }
                for Candidate {
                    at: (id, pc),
                    hits,
                    hints,
                } in parse(&text, &hash)?
                {
                    if id == view.header.entry_func || !compiled.contains(&id) {
                        continue;
                    }
                    let Ok(f) = analyze(view, id) else { continue };
                    let Some(&start) = f.pc_to_idx.get(&pc) else {
                        continue;
                    };
                    let Some(end) = f
                        .insts
                        .iter()
                        .rposition(|inst| inst.pc > pc && backedge(inst.op) == Some(pc))
                    else {
                        continue;
                    };
                    if f.start != Start::Entry || !f.needs_budget {
                        continue;
                    }
                    let score = u128::from(hits) * (end - start + 1) as u128;
                    choices.push((std::cmp::Reverse(score), id, pc, start, end, hints));
                }
            }
            choices.sort_by_key(|c| (c.0, c.1, c.2));
            for (work, id, pc, start, end, hints) in choices {
                let f = analyze(view, id)?;
                let namespace = format!("ib4_{id}_{pc}");
                match compile::lower_as(view, &f, start, end, hints, Some(&namespace), policy) {
                    Ok((code, exits)) => {
                        let key = if inferred { "score" } else { "work" };
                        eprintln!("typed turn {id}:{pc} {key}={}", work.0);
                        regions.insert(
                            (id, pc),
                            Region {
                                live: f.live_in[start],
                                code: Some(code),
                                exits,
                            },
                        );
                        if regions.len() == limit {
                            break;
                        }
                    }
                    Err(reason) => eprintln!("turn rejected {id}:{pc} {reason}"),
                }
            }
        }
        let labels = regions
            .iter()
            .flat_map(|(&(id, _), r)| r.exits.iter().map(move |&pc| (id, pc)))
            .collect();
        Ok(Self {
            labels,
            hash,
            train,
            policy,
            log,
            trace,
            regions,
        })
    }

    pub(crate) fn emit(&self, out: &mut String, ctx: &EmitCtx<'_>, i: usize) {
        let f = ctx.fa;
        let pc = f.insts[i].pc;
        let id = f.fn_id;
        if self.labels.contains(&(id, pc)) {
            writeln!(out, "turn_finish_{pc}: ;").unwrap();
        }
        let Some(region) = self.regions.get(&(id, pc)) else {
            return;
        };
        if f.start != Start::Entry || !f.needs_budget {
            return;
        }
        let p = ctx.prefix;
        writeln!(out,"    if (budget>1u && fp->mod_id==vm->cur_module_id && fp->fn_id=={id}u && {id}u<vm->num_funcs && vm->funcs[{id}].aot_fn=={p}_fn_{id}) {{").unwrap();
        if !ctx.frame_backed {
            out.push_str(&crate::lazy_captures::decode(ctx.fa, ctx.lazy, &f.insts));
            for r in region.live.iter() {
                writeln!(out, "        fp->regs[{r}]=r{r};").unwrap();
            }
        }
        writeln!(
            out,
            "        extern uint64_t {p}_turn(VmState*,CallFrame*,uint32_t,uint32_t);"
        )
        .unwrap();
        writeln!(
            out,
            "        uint64_t remaining={p}_turn(vm,fp,{pc}u,budget);"
        )
        .unwrap();
        if !self.train {
            out.push_str("        if(remaining!=budget){budget=(uint32_t)remaining;\n");
            ctx.reset_after_region(out);
            for &target in &region.exits {
                writeln!(out, "        if ((remaining>>32)=={target}u) {{").unwrap();
                ctx.reload(out, f.live_in[f.pc_to_idx[&target]]);
                writeln!(out, "        goto turn_finish_{target};}}").unwrap();
            }
            ctx.reload(out, region.live);
            out.push_str("        }\n");
        }
        out.push_str("    }\n");
    }

    pub(crate) fn footer(&self, out: &mut String, p: &str, len: usize) {
        if !self.train && self.regions.is_empty() {
            return;
        }
        writeln!(out,"\n#define IBEX_AOT_INLINE_TURNS 1\n#define ibex_ssa_ibc {p}_ibc_bytes\nextern int32_t ibex_turn_matches(const VmState *,const uint8_t *,size_t,uint32_t);").unwrap();
        if self.trace && !self.train {
            out.push_str("#define TURN_TRACE 1\n");
        }
        if let Some(log) = self.log {
            writeln!(out, "#define LOG_CAP {log}u").unwrap();
        }
        out.push_str(&GUARD.replace("#include \"ibex_turn_guards.h\"", super::super::GUARDS));
        let mut body = String::new();
        if self.train {
            if self.policy >= Policy::Branches {
                out.push_str("#define TURN_BRANCHES 1\n");
            }
            if self.policy >= Policy::Indexes {
                out.push_str("#define TURN_INDEXES 1\n");
            }
            if self.policy >= Policy::Buffers {
                out.push_str("#define TURN_BUFFERS 1\n");
            }
            if self.policy >= Policy::Records {
                out.push_str("#define TURN_RECORDS 1\n");
            }
            out.push_str(&prelude(&self.hash, len));
            let mut sites = String::new();
            for (&(id, pc), region) in &self.regions {
                let regs = region
                    .live
                    .iter()
                    .map(|r| r.to_string())
                    .collect::<Vec<_>>();
                let values = if regs.is_empty() {
                    "0".into()
                } else {
                    regs.join(",")
                };
                writeln!(
                    sites,
                    "{{{id},{pc},{p}_fn_{id},(const unsigned char[]){{{values}}},{},0}},",
                    regs.len()
                )
                .unwrap();
            }
            if sites.is_empty() {
                sites.push_str("{UINT32_MAX,0,NULL,NULL,0,0},")
            }
            out.push_str(&OBSERVE.replace("/* SITES */", &sites));
            body.push_str("observe(vm,fp,pc);");
        } else {
            writeln!(out, "#define IMAGE_LEN {len}u").unwrap();
            for (&(owner, pc), region) in &self.regions {
                writeln!(out, "#define OWNER {owner}u").unwrap();
                out.push_str(region.code.as_ref().unwrap());
                out.push_str("#undef OWNER\n");
                writeln!(
                    body,
                    "if(fp->fn_id=={owner}u&&pc=={pc}u) return ib4_{owner}_{pc}_turn(vm,fp,budget);"
                )
                .unwrap();
            }
        }
        writeln!(out,"\n__attribute__((visibility(\"hidden\"))) uint64_t {p}_turn(VmState *vm, CallFrame *fp, uint32_t pc, uint32_t budget){{{body}return budget;}}").unwrap();
    }
}
