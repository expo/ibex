//! @ref LLP 0037.000#19 — inspect the actual object build, one admitted body at a time.

use std::{
    collections::BTreeMap,
    fs,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};

use ibex_bc::ModuleView;
use ibex_ssa::{
    arch::CompiledCode,
    arch::aarch64::{BranchFlow, machine},
    driver_obj::ObjFormat,
    hir::{BlockId, Effect, HirBlock, HirFunction, Terminator, ValId},
    lir::LirFunction,
    rules::inst_deopt_id,
};
use serde_json::{Value, json};

use crate::aot_report::Report;

/// Stream to a private sibling so a failed compile, budget check or write
/// never publishes half a bundle or combines files from different builds.
pub(super) struct Bundle {
    path: PathBuf,
    staging: PathBuf,
}

fn require_new(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Ok(_) => Err(format!(
            "--aot-inspect requires a new directory: {} already exists",
            path.display()
        )),
        Err(e) => Err(format!("--aot-inspect {}: {e}", path.display())),
    }
}

impl Bundle {
    pub(super) fn new(path: PathBuf) -> Result<Self, String> {
        require_new(&path)?;
        let nonce = getrandom::u64().map_err(|e| format!("--aot-inspect: {e}"))?;
        let staging = path.with_file_name(format!(".ibex-inspect-{nonce:016x}"));
        fs::create_dir(&staging).map_err(|e| format!("--aot-inspect {}: {e}", path.display()))?;
        Ok(Self { path, staging })
    }

    fn write(&self, file: &str, value: &impl serde::Serialize) -> Result<(), String> {
        let error =
            |e: std::io::Error| format!("--aot-inspect {}: {e}", self.path.join(file).display());
        let mut out = BufWriter::new(fs::File::create_new(self.staging.join(file)).map_err(error)?);
        serde_json::to_writer(&mut out, value).map_err(|e| error(e.into()))?;
        out.write_all(b"\n")
            .and_then(|_| out.flush())
            .map_err(error)
    }

    pub(super) fn finish(mut self, report: &Report) -> Result<(), String> {
        self.write("index.json", report)?;
        require_new(&self.path)?;
        fs::rename(&self.staging, &self.path)
            .map_err(|e| format!("--aot-inspect {}: {e}", self.path.display()))?;
        self.staging.clear();
        Ok(())
    }

    pub(super) fn write_function(
        &self,
        view: &ModuleView<'_>,
        code: &CompiledCode,
        kind: &str,
        ssa: Option<(&HirFunction, &LirFunction)>,
        fragments: &[machine::Fragment],
    ) -> Result<(), String> {
        let id = code.fn_id;
        let error = |e| format!("--aot-inspect fn#{id}: {e}");
        ibex_bc::verify_function(view, id).map_err(|e| error(e.to_string()))?;
        let meta = view
            .function_meta(id)
            .ok_or_else(|| error("missing metadata".into()))?;
        let name = view
            .string_to_rust(meta.name_str)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "<anonymous>".into());
        let body = view
            .function_code(&meta)
            .ok_or_else(|| error("missing bytecode".into()))?;
        let decoded = ibex_bc::decode::decode_all(body).map_err(|e| error(e.to_string()))?;
        let bytecode: Vec<_> = decoded
            .iter()
            .map(|d| {
                json!({
                    "pc": d.pc, "len": d.len, "opcode": format!("{:?}", d.opcode),
                    "op": format!("{:?}", d.op),
                })
            })
            .collect();
        let mut function = json!({
            "fnId": id, "name": name, "kind": kind, "bytecode": bytecode,
            "arch": format!("{:?}", code.arch), "textBytes": code.bytes.len(),
            "hotBytes": code.hot_len, "coldBytes": code.farcode_len(),
            "rootSlots": code.num_root_slots, "deoptStubs": code.deopt_stubs,
            "blocks": [], "recovery": [], "exits": [], "lir": null,
        });
        if let Some((hir, lir)) = ssa {
            function["lir"] = json!({
                "intStack": lir.num_int_stack, "fpStack": lir.num_fp_stack,
                "hasGcSafepoint": lir.has_gc_safepoint,
                "usedFpMask": lir.used_fp_mask, "callLiveGpMask": lir.call_live_gp_mask,
                "callLiveFpMask": lir.call_live_fp_mask,
            });
            // @ref LLP 0037.000#20 — show the chosen path beside its ordinary SSA fallback.
            if let Some(predicate) = lir.record_predicate() {
                use ibex_ssa::regions::Edge;
                let target = |edge| match edge {
                    Edge::Compare(id) => json!({"compare": id}),
                    Edge::Return(value) => json!({"return": value}),
                };
                let tests: Vec<_> = predicate
                    .decisions
                    .iter()
                    .map(|d| {
                        json!({
                            "block": d.block, "pc": d.test.pc, "op": format!("{:?}", d.test.op),
                            "reads": d.test.fields.map(|f| json!({
                                "pc": f.pc, "receiverRegister": f.receiver, "atom": f.atom,
                                "key": view.string_to_rust(u32::from(f.atom)), "ic": f.ic,
                            })),
                            "yes": target(d.yes), "no": target(d.no),
                        })
                    })
                    .collect();
                function["recordPredicate"] = json!({
                    "onMiss": {"kind":"retry-ssa", "fnId": predicate.function, "pc":predicate.retry_pc},
                    "guards": ["ordinary-object", "own-inline", "in-bounds", "smi-or-boxed-double"],
                    "comparisons": tests,
                });
            }
            if !code.block_calls().is_empty() {
                function["blockCounterCallOffsets"] = json!(code.block_calls());
            }
            let ir = Graph { hir, lir };
            function["blocks"] = Value::Array(hir.blocks.iter().map(|b| ir.block(b)).collect());
            if fragments.is_empty() {
                for (id, range) in code.block_ranges().iter().enumerate() {
                    function["blocks"][id]["hotRange"] = json!([range.start, range.end]);
                }
            } else {
                machine_ranges(&mut function, hir.blocks.len(), fragments);
            }
            // Rewrites leave unused maps in the arena. Retain their IDs so
            // that an instruction, an exit and a register map agree.
            let exits = ibex_ssa::recovery::analyze(hir, lir);
            let mut referenced = vec![false; hir.deopts.len()];
            for site in &exits {
                referenced[site.map as usize] = true;
            }
            function["recovery"] = Value::Array(
                hir.deopts
                    .iter()
                    .enumerate()
                    .map(|(id, map)| {
                        let regs: Vec<_> = map
                            .reg_map
                            .iter()
                            .map(|&(reg, val)| ir.register(Some(reg), val))
                            .collect();
                        json!({ "id": id, "pc": map.bc_pc, "regs": regs, "referenced": referenced[id] })
                    })
                    .collect(),
            );
            function["exits"] = Value::Array(exits.into_iter().map(|exit| json!({
                "block": exit.block, "pc": exit.pc, "map": exit.map, "kind": exit.kind,
                "afterCall": exit.after_call, "destination": exit.destination, "recipes": exit.recipes,
            })).collect());
        }
        self.write(&format!("{id}.json"), &function)
    }
}

// @ref LLP 0037.000#24 — preserve physical order and all disjoint ranges.
// Edge targets stay in the original function's offset space across placements.
fn machine_ranges(function: &mut Value, blocks: usize, fragments: &[machine::Fragment]) {
    let mut ranges = vec![Vec::new(); blocks];
    let mut layout = Vec::with_capacity(fragments.len());
    for f in fragments {
        ranges[f.block as usize].push([f.start, f.end]);
        let edges: Vec<_> = f.edges.iter().map(|&(counter, target, hits)| {
            json!({"counter": counter, "target": target, "hits": hits})
        }).collect();
        layout.push(json!({
            "block": f.block, "original": f.original, "start": f.start, "end": f.end,
            "edges": edges,
        }));
    }
    for (id, ranges) in ranges.into_iter().enumerate() {
        function["blocks"][id]["hotRanges"] = json!(ranges);
    }
    function["machineBlocks"] = Value::Array(layout);
}

impl Drop for Bundle {
    fn drop(&mut self) {
        if !self.staging.as_os_str().is_empty() {
            let _ = fs::remove_dir_all(&self.staging);
        }
    }
}

struct Graph<'a> {
    hir: &'a HirFunction,
    lir: &'a LirFunction,
}

fn ids(vals: &[ValId]) -> Vec<u32> {
    vals.iter().map(|v| v.0).collect()
}

impl Graph<'_> {
    fn register(&self, reg: Option<u8>, val: ValId) -> Value {
        let inst = self.hir.inst(val);
        let mut entry = json!({
            "reg": reg, "val": val.0, "type": format!("{:?}", inst.ty.repr),
            "loc": format!("{:?}", self.lir.val_loc[val.0 as usize]),
        });
        if inst.dead {
            entry["deadDefinition"] = json!({"pc": inst.bc_pc, "op": format!("{:?}", inst.op)});
        }
        entry
    }

    fn block(&self, b: &HirBlock) -> Value {
        let i = b.id.0 as usize;
        let regs = self.hir.block_param_bc_regs.get(i);
        let params: Vec<_> = b
            .params
            .iter()
            .enumerate()
            .map(|(j, &v)| self.register(regs.and_then(|r| r.get(j)).copied(), v))
            .collect();
        let insts: Vec<_> = b.insts.iter().map(|id| &self.hir.insts[id.0 as usize])
            .filter(|inst| !inst.dead).map(|inst| {
                let mut uses = Vec::new();
                inst.op.for_each_use(|v| uses.push(v.0));
                let effects = inst.op.effect();
                json!({
                    "id": inst.id.0, "pc": inst.bc_pc, "op": format!("{:?}", inst.op),
                    "val": inst.val.0, "uses": uses, "type": format!("{:?}", inst.ty.repr),
                    "tags": inst.ty.tags, "loc": format!("{:?}", self.lir.val_loc[inst.val.0 as usize]),
                    "effect": effects.0, "mayGc": effects.has(Effect::MAY_GC),
                    "mayThrow": effects.has(Effect::MAY_THROW), "map": inst_deopt_id(&inst.op),
                })
            }).collect();
        let edge = |arm: &str, target: &BlockId, args: &[ValId], backedge: bool| {
            json!({
                "arm": arm, "target": target.0, "args": ids(args), "backedge": backedge,
            })
        };
        let mut block = json!({
            "id": b.id.0, "pc": b.bc_pc, "params": params, "insts": insts,
            "term": format!("{:?}", b.term), "edges": [],
            "liveIn": ids(&self.lir.block_live_in[i]), "liveOut": ids(&self.lir.block_live_out[i]),
        });
        match &b.term {
            Terminator::Return(v) => block["return"] = json!(v.0),
            Terminator::Deopt { deopt } => block["map"] = json!(deopt),
            Terminator::Jump {
                target,
                args,
                is_backedge,
            } => {
                block["edges"] = Value::Array(vec![edge("jump", target, args, *is_backedge)]);
            }
            Terminator::Branch {
                cond,
                then_bb,
                then_args,
                else_bb,
                else_args,
                then_backedge,
                else_backedge,
            } => {
                block["cond"] = json!(cond.0);
                block["edges"] = Value::Array(vec![
                    edge("then", then_bb, then_args, *then_backedge),
                    edge("else", else_bb, else_args, *else_backedge),
                ]);
            }
        }
        block
    }
}

// @ref LLP 0037.000#24 — both diagnostics require a standalone object.
// Machine probes are inserted after normal SSA emission.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Probes { Ssa, Machine }

pub(super) fn probes() -> Option<Probes> {
    match std::env::var("IBEX_AOT_COUNT_BLOCKS").as_deref() {
        Ok("1") => Some(Probes::Ssa),
        Ok("machine") => Some(Probes::Machine),
        _ => None,
    }
}

#[derive(Default)]
pub(super) struct BlockOptions {
    pub count_blocks: bool,
    train_machine: bool,
    profile: Option<BlockProfile>,
}

impl BlockOptions {
    pub(super) fn read(
        view: &ModuleView<'_>, format: ObjFormat, budget_kb: Option<u64>, inspect: Option<&Bundle>,
    ) -> Result<Self, String> {
        let probes = probes();
        let path = std::env::var_os("IBEX_AOT_BLOCK_PROFILE");
        if (probes.is_some() || path.is_some())
            && (!ibex_ssa::BLOCK_PROFILES || format != ObjFormat::MachOAarch64 || budget_kb.is_some())
        {
            return Err("block profiles require arm64 Mach-O AOT without a text budget".into());
        }
        if probes.is_some() && path.is_some() {
            return Err("collect and consume a block profile in separate builds".into());
        }
        if let Some(mode) = probes && inspect.is_none() {
            let flag = if mode == Probes::Ssa { "1" } else { "machine" };
            return Err(format!("IBEX_AOT_COUNT_BLOCKS={flag} requires --aot-inspect on standalone arm64 Mach-O"));
        }
        let profile = path.map(|path| BlockProfile::read(path.as_ref(), view)).transpose()?;
        Ok(Self {
            count_blocks: probes == Some(Probes::Ssa),
            train_machine: probes == Some(Probes::Machine),
            profile,
        })
    }

    pub(super) fn ssa_profile(&self) -> Option<&BlockProfile> {
        self.profile.as_ref().filter(|p| !p.machine)
    }

    pub(super) fn machine_body(
        &self, hir: &HirFunction, lir: &LirFunction, code: CompiledCode,
    ) -> Result<(CompiledCode, Vec<machine::Fragment>), String> {
        let candidate = if self.train_machine {
            machine::apply(hir, lir, &code, None)?
        } else if let Some(profile) = self.profile.as_ref().filter(|p| p.machine)
            && let Some(sites) = profile.by_function.get(&code.fn_id)
        {
            // The emitter checks the ordinary body's fingerprint, every
            // counter identity and code size. Any failed trial keeps that body.
            machine::apply(hir, lir, &code, Some(sites)).ok().flatten()
                .filter(|(placed, _)| placed.block_calls().is_empty())
        } else {
            None
        };
        Ok(candidate.unwrap_or((code, Vec::new())))
    }
}

// @ref LLP 0037.000#21 — individual label hits are hints, never a proof
// that a branch is impossible. Consume one complete standalone census.
#[derive(Default)]
pub(super) struct BlockProfile {
    machine: bool,
    by_function: BTreeMap<u32, BTreeMap<u32, (u32, u64)>>,
    ordered: BTreeMap<(u32, u32), ([u32; 2], BranchFlow)>,
}

pub(super) struct Placement {
    pub visits: Vec<u64>,
    pub flows: Vec<Option<BranchFlow>>,
}

impl BlockProfile {
    pub(super) fn read(path: &Path, view: &ModuleView<'_>) -> Result<Self, String> {
        let log = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(
            &log,
            ibex_vm::aot_rt::fnv1a64(view.bytes),
            view.header.num_functions,
        )
    }

    fn parse(log: &str, ibc: u64, functions: u32) -> Result<Self, String> {
        #[derive(serde::Deserialize)]
        struct Visit {
            module_id: u32,
            fn_id: u32,
            block: u32,
            pc: u32,
            hits: u64,
            successors: Option<[u32; 2]>,
            first_hits: Option<u64>,
            changes: Option<u64>,
        }
        #[derive(serde::Deserialize)]
        struct End {
            ibc: u64,
            rows: usize,
        }
        let mut profile = Self::default();
        let mut rows = 0;
        let mut done = false;
        for line in log.lines() {
            if let Some(data) = line.strip_prefix("IBEX_AOT_BLOCK ") {
                let v: Visit =
                    serde_json::from_str(data).map_err(|e| format!("block visit: {e}"))?;
                if done || v.module_id != 0 || v.fn_id >= functions || v.hits == 0 {
                    return Err("invalid block visit or multiple runs".into());
                }
                // @ref LLP 0037.000#24 — a run must cover a single graph,
                // even when the two kinds of probes appear in different functions.
                let machine = |id: u32| id & 0x8000_0000 != 0;
                if rows == 0 { profile.machine = machine(v.block); }
                if machine(v.block) != profile.machine || v.successors.is_some_and(|ids|
                    ids.into_iter().any(|id| machine(id) != profile.machine))
                {
                    return Err("mixed machine and SSA block profiles".into());
                }
                let sites = profile.by_function.entry(v.fn_id).or_default();
                if sites.insert(v.block, (v.pc, v.hits)).is_some() {
                    return Err("duplicate block visit".into());
                }
                // @ref LLP 0037.000#23 — a binary outcome sequence
                // cannot change more than twice per minority visit.
                match (v.successors, v.first_hits, v.changes) {
                    (None, None, None) => {}
                    (Some(ids), Some(a), Some(changes)) if ids[0] != ids[1]
                        && a > 0 && a < v.hits && changes > 0 && changes < v.hits
                        && changes <= a.min(v.hits - a).saturating_mul(2) => {
                        let flow = BranchFlow { hits: [a, v.hits - a], changes };
                        profile.ordered.insert((v.fn_id, v.block), (ids, flow));
                    }
                    _ => return Err("invalid block successors".into()),
                }
                rows += 1;
            } else if let Some(data) = line.strip_prefix("IBEX_AOT_BLOCK_END ") {
                let end: End =
                    serde_json::from_str(data).map_err(|e| format!("block totals: {e}"))?;
                if done || rows == 0 || rows != end.rows || ibc != end.ibc {
                    return Err("block profile does not match bytecode or visit count".into());
                }
                done = true;
            }
        }
        done.then_some(profile)
            .ok_or_else(|| "incomplete block profile".into())
    }

    // @ref LLP 0037.000#23 — weighted placement also considers
    // frequently executed acyclic decisions and fully visited loops.
    pub(super) fn placement(&self, hir: &HirFunction) -> Option<Placement> {
        let hits = self.by_function.get(&hir.fn_id)?;
        let weighted = ibex_ssa::arch::aarch64::weighted_edges();
        let guided = std::env::var("IBEX_AOT_ARM_SELECT").as_deref() == Ok("profile");
        if hits.get(&0)?.1 == 0 { return None; }
        if weighted || guided {
            if !hir.blocks.iter().any(|b| matches!(b.term, Terminator::Branch { .. })
                && hits.get(&b.id.0).is_some_and(|&(_, n)| n >= 1000))
            {
                return None;
            }
        } else if hits[&0].1 < 1000 || !hir.blocks.iter().any(|b| matches!(b.term,
            Terminator::Jump { is_backedge: true, .. }
            | Terminator::Branch { then_backedge: true, .. }
            | Terminator::Branch { else_backedge: true, .. }))
        {
            return None;
        }
        let mut visits = vec![0; hir.blocks.len()];
        for (&id, &(pc, count)) in hits {
            if hir.blocks.get(id as usize)?.bc_pc != pc { return None; }
            visits[id as usize] = count;
        }
        if !weighted && !guided && !visits.contains(&0) { return None; }
        let mut flows = vec![None; visits.len()];
        for b in &hir.blocks {
            let Terminator::Branch { then_bb, else_bb, .. } = b.term else { continue };
            let Some(&(ids, mut flow)) = self.ordered.get(&(hir.fn_id, b.id.0)) else { continue };
            let targets = [then_bb.0, else_bb.0];
            if ids == [targets[1], targets[0]] { flow.hits.reverse(); }
            else if ids != targets { continue; }
            // Forwarded backedges and interrupted calls can skip labels.
            if targets.into_iter().zip(flow.hits).all(|(id, n)| visits[id as usize] >= n) {
                flows[b.id.0 as usize] = Some(flow);
            }
        }
        // In the select-only control keep the ordinary layout unchanged.
        if guided && !weighted { visits.clear(); }
        Some(Placement { visits, flows })
    }

    pub(super) fn return_pc(&self, hir: &HirFunction) -> Option<u32> {
        let hits = self.by_function.get(&hir.fn_id)?;
        if hits.len() != 2 || hir.has_exc_handlers || hir.has_cold_deopt {
            return None;
        }
        let &(0, entries) = hits.get(&0)? else {
            return None;
        };
        let Terminator::Branch {
            then_bb,
            else_bb,
            then_backedge: false,
            else_backedge: false,
            ..
        } = hir.blocks.first()?.term
        else {
            return None;
        };
        for id in [then_bb, else_bb] {
            if id.0 == 0 {
                continue;
            }
            let Some(&(pc, visits)) = hits.get(&id.0) else {
                continue;
            };
            let block = hir.blocks.get(id.0 as usize)?;
            if block.bc_pc == pc
                && matches!(block.term, Terminator::Return(_))
                && entries >= 1000
                && visits <= entries
                && entries - visits <= entries / 100
            {
                return Some(pc);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{arguments, run, sha256_hex_bytes};
    use std::ffi::OsString;

    #[test]
    fn machine_profiles_keep_full_width_ids_and_cannot_mix_with_ssa() {
        let row = |function: u32, id: u32| {
            format!("IBEX_AOT_BLOCK {}\n", json!({
                "fn_id": function, "module_id":0, "block":id, "pc":u32::MAX, "hits":4096,
            }))
        };
        let end = "IBEX_AOT_BLOCK_END {\"ibc\":42,\"rows\":2}\n";
        let first = row(0, 0x8000_0020);
        let second = row(0, 0x8000_0021);
        let valid = format!("{first}{second}{end}");
        let options = BlockOptions {
            profile: Some(BlockProfile::parse(&valid, 42, 2).unwrap()),
            ..Default::default()
        };
        assert!(options.ssa_profile().is_none());
        let profile = options.profile.unwrap();
        assert_eq!(profile.by_function[&0][&0x8000_0021], (u32::MAX, 4096));
        for mixed in [
            format!("{first}{}{end}", row(0, 0)),
            format!("{}{first}{end}", row(1, 0)),
            valid.replacen('}', r#","successors":[2147483672,1],"first_hits":3,"changes":2}"#, 1),
        ] {
            assert!(BlockProfile::parse(&mixed, 42, 2).is_err(), "{mixed}");
        }
    }

    #[test]
    fn machine_inspection_keeps_fragment_order_and_disjoint_ranges() {
        let mut f = json!({"blocks":[{},{},{}]});
        let fragments = [
            machine::Fragment { block: 0, original: 24, start: 24, end: 32,
                edges: vec![(0x8000_0019, 48, 32), (0x8000_0018, 32, 1)] },
            machine::Fragment { block: 1, original: 48, start: 32, end: 52, edges: vec![] },
            machine::Fragment { block: 0, original: 32, start: 52, end: 68, edges: vec![] },
        ];
        machine_ranges(&mut f, 3, &fragments);
        assert_eq!(f["blocks"][0]["hotRanges"], json!([[24,32],[52,68]]));
        assert!(f["blocks"][0].get("hotRange").is_none());
        assert_eq!(f["blocks"][2]["hotRanges"], json!([]));
        assert_eq!(f["machineBlocks"][1]["original"], 48);
        assert_eq!(f["machineBlocks"][0]["edges"][0],
            json!({"counter":0x8000_0019u32, "target":48, "hits":32}));
    }

    #[test]
    fn profile_requires_one_complete_run_and_a_dominant_direct_return() {
        let row = |block, pc, hits| {
            format!(
                "IBEX_AOT_BLOCK {}\n",
                json!({
                    "module_id":0, "fn_id":1, "block":block, "pc":pc, "hits":hits,
                })
            )
        };
        let end = "IBEX_AOT_BLOCK_END {\"ibc\":42,\"rows\":2}\n";
        let entry = row(0, 0, 1000);
        let hot = row(2, 23, 990);
        let valid = format!("{entry}{hot}{end}");
        for bad in [
            String::new(),
            entry.clone(),
            format!("{entry}{end}"),
            format!("{entry}{entry}{end}"),
            valid.repeat(2),
            format!("{valid}{hot}"),
            format!("{entry}{}{end}", row(2, 23, 0)),
            valid.replace("module_id\":0", "module_id\":1"),
        ] {
            assert!(BlockProfile::parse(&bad, 42, 2).is_err(), "{bad}");
        }
        assert!(BlockProfile::parse(&valid, 43, 2).is_err());
        assert!(BlockProfile::parse(&valid, 42, 1).is_err());
        let mut hir = HirFunction::new(1, 1, 0);
        hir.new_block(0);
        let a = hir.new_block(12);
        let b = hir.new_block(23);
        hir.blocks[0].term = Terminator::Branch {
            cond: ValId(0),
            then_bb: a,
            else_bb: b,
            then_args: vec![],
            else_args: vec![],
            then_backedge: false,
            else_backedge: false,
        };
        hir.blocks[2].term = Terminator::Return(ValId(0));
        let binary = |data: &str| {
            format!("{}{}{}{}",
                entry.replace('}', &format!(",{data}}}")), row(1, 12, 400),
                row(2, 23, 600), end.replace("rows\":2", "rows\":3"))
        };
        let ordered = binary(r#""successors":[2,1],"first_hits":600,"changes":382"#);
        let profile = BlockProfile::parse(&ordered, 42, 2).unwrap();
        if let Some(plan) = profile.placement(&hir) {
            let flow = plan.flows[0].unwrap();
            assert_eq!(flow.hits, [400, 600]);
            assert_eq!(flow.changes, 382);
            hir.blocks[2].bc_pc = 22;
            assert!(profile.placement(&hir).is_none());
            hir.blocks[2].bc_pc = 23;
        }
        for bad in [
            r#""successors":[2,1],"first_hits":600"#,
            r#""successors":[2,2],"first_hits":600,"changes":382"#,
            r#""successors":[2,1],"first_hits":1001,"changes":1"#,
            r#""successors":[2,1],"first_hits":600,"changes":801"#,
        ] {
            assert!(BlockProfile::parse(&binary(bad), 42, 2).is_err());
        }
        for (site, expected) in [
            (hot, Some(23)),
            (row(2, 23, 989), None),
            (row(2, 23, 1001), None),
            (row(2, 22, 1000), None),
            (row(1, 12, 1000), None),
        ] {
            let profile = BlockProfile::parse(&format!("{entry}{site}{end}"), 42, 2).unwrap();
            assert_eq!(profile.return_pc(&hir), expected);
        }
        let profile = BlockProfile::parse(&valid, 42, 2).unwrap();
        hir.has_exc_handlers = true;
        assert_eq!(profile.return_pc(&hir), None);
    }

    // @ref LLP 0037.000#23 — the same bodies must also be correct
    // when a training input was biased in the opposite direction.
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[test]
    #[ignore = "requires clang and IBEX_AOT_RT_LIB built with aot-census"]
    fn selected_values_and_weighted_edges_preserve_recovery() {
        use ibex_compile::{CompileOptions, compile_source};
        use ibex_ssa::{
            CompileConfig, arch::{TargetArch, aarch64::emit_with_visits},
            build::BuildConfig, compile_function_detailed,
            driver_obj::{ObjFormat, emit_standalone_object}, snapshot::FeedbackSnapshot,
        };
        use std::process::Command;
        if !ibex_ssa::BLOCK_PROFILES { return; }
        let bytes = compile_source(r#"
            function count(t){let n=0;for(let i=0;i<t.length;i++){if(t[i]===0)n++}return n}
            function choose(x,a,b){return x?a:b}
            function same(x,y,a,b){let out; if(x===y)out=a;else out=b;return out}
            function guarded(x,a,b){return x?a.value:b}
            function branch(x,a,b){let t=b;if(x)t=a;return t}
            const a={},b={},tags=new Uint8Array([0,4,0,0,3,9,0]);
            for(let k=0;k<1024;k++) if(same(k,k,a,b)!==a) throw "equality";
            if(count(new Uint8Array(1200))!==1200) throw "loop";
            let hits=0;
            const getter={get value(){hits++;if(hits===3)throw 4;return a}};
            for(let k=0;k<32;k++){
                const flag=k%2!==0, expected=flag?a:b;
                if(choose(flag,a,b)!==expected || branch(flag,a,b)!==expected) throw "identity";
                if(!Object.is(choose(flag,-0,NaN),flag?-0:NaN)) throw "bits";
                if(same(NaN,NaN,a,b)!==b || same(-0,0,a,b)!==a) throw "numeric";
                if(same("ab","a"+"b",a,b)!==a || count(tags)!==4) throw "result";
                try { if(guarded(flag,getter,b)!==expected) throw "getter" }
                catch(e){ if(e!==4 || k!==5) throw e }
            }
            if(hits!==16) throw "duplicate read";
            console.log(hits,count([NaN,-0,0,"0",null,{},1]));
        "#, &CompileOptions { is_script: true, ..Default::default() }).unwrap();
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let rt = std::env::var_os("IBEX_AOT_RT_LIB").unwrap();
        let dir = std::env::temp_dir().join(format!("ibex-choice-{}", getrandom::u64().unwrap()));
        fs::create_dir(&dir).unwrap();
        let link = |name: &str, bodies: &[CompiledCode]| {
            let obj = emit_standalone_object(ObjFormat::MachOAarch64, &bytes,
                view.header.num_functions as usize, bodies).unwrap();
            let file = dir.join(name);
            let object = file.with_extension("o");
            fs::write(&object, obj).unwrap();
            assert!(Command::new("clang").arg(object).arg(&rt)
                .args(["-Wl,-dead_strip", "-o"]).arg(&file).status().unwrap().success());
            file
        };
        let mut regular = Vec::new();
        let mut reversed = Vec::new();
        let mut graphs = Vec::new();
        let mut measured = Vec::new();
        let training = BlockOptions { train_machine: true, ..Default::default() };
        for id in 1..=5 {
            let (h, lir, code) = compile_function_detailed(
                &view, id, &FeedbackSnapshot::default(), CompileConfig {
                    target: TargetArch::Aarch64, verify_always: true, aarch64_jscvt: false,
                    build: BuildConfig { skip_profitability: true, ..Default::default() },
                    ..Default::default()
                }).unwrap();
            let mut visits = vec![4096; h.blocks.len()];
            for n in visits.iter_mut().skip(1).step_by(2) { *n = 1; }
            reversed.push(emit_with_visits(&h, &lir, false, &visits).unwrap());
            let (body, fragments) = training.machine_body(&h, &lir, code.clone()).unwrap();
            assert_eq!(fragments.is_empty(), body.block_calls().is_empty());
            measured.push(body);
            graphs.push((h, lir));
            regular.push(code);
        }
        let vm = link("vm", &[]);
        let normal = link("normal", &regular);
        let biased = link("biased", &reversed);
        // @ref LLP 0037.000#24 — consume a real run with opaque machine
        // edge IDs. A stale code stamp must suppress the entire function trial.
        let diagnostic = link("probe", &measured);
        let sample = Command::new(&diagnostic).output().unwrap();
        let log = String::from_utf8(sample.stderr).unwrap();
        assert!(sample.status.success(), "{log}");
        let parse = || BlockProfile::parse(&log, ibex_vm::aot_rt::fnv1a64(&bytes),
            view.header.num_functions).unwrap();
        let options = BlockOptions { profile: Some(parse()), ..Default::default() };
        assert!(options.ssa_profile().is_none());
        let mut stale = parse();
        for sites in stale.by_function.values_mut() {
            sites.values_mut().next().unwrap().0 ^= 1;
        }
        let stale = BlockOptions { profile: Some(stale), ..Default::default() };
        let mut changed = false;
        let mut placed = Vec::new();
        for ((h, lir), original) in graphs.iter().zip(regular) {
            let (fallback, ranges) = stale.machine_body(h, lir, original.clone()).unwrap();
            assert!(ranges.is_empty());
            assert_eq!(fallback.bytes, original.bytes);
            let (body, fragments) = options.machine_body(h, lir, original.clone()).unwrap();
            assert!(body.block_calls().is_empty() && body.bytes.len() <= original.bytes.len());
            if !fragments.is_empty() {
                assert!(body.block_ranges().is_empty());
                assert_ne!(body.bytes, original.bytes);
                assert!(fragments.iter().flat_map(|f| &f.edges).any(|&(_, _, n)| n >= 1000));
                changed = true;
            }
            placed.push(body);
        }
        assert!(changed, "no machine trial admitted: {log}");
        let production = link("placed", &placed);
        for stress in ["0", "1"] {
            for grant in [None, Some("1"), Some("7"), Some("31")] {
                let run = |path: &Path| {
                    let mut cmd = Command::new(path);
                    cmd.arg("--print-fuel").env("IBEX_GC_STRESS", stress);
                    if let Some(n) = grant { cmd.args(["--step-fuel", n]); }
                    let output = cmd.output().unwrap();
                    let log = String::from_utf8(output.stderr).unwrap();
                    assert!(output.status.success(), "{log}");
                    let fuel: Vec<_> = log.lines().filter(|s| s.starts_with("fuel_spent=")
                        || s.starts_with("pauses=")).map(str::to_owned).collect();
                    assert_eq!(fuel.len(), 1 + usize::from(grant.is_some()));
                    if path != vm && grant.is_none() {
                        assert!(log.contains(r#""entered_functions":5,"#), "{log}");
                    }
                    if path != diagnostic {
                        assert!(!log.contains("IBEX_AOT_BLOCK "), "{log}");
                    }
                    (output.stdout, fuel)
                };
                let reference = run(&vm);
                assert_eq!(run(&normal), reference);
                assert_eq!(run(&biased), reference);
                assert_eq!(run(&diagnostic), reference);
                assert_eq!(run(&production), reference);
            }
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn inspect_requires_an_object_and_a_separate_directory() {
        for args in [
            &["in.js", "-o", "in.ibc", "--aot-inspect", "ir"][..],
            &["in.js", "--emit-obj", "in.o", "--aot-inspect"],
            &["in.js", "--emit-obj", "ir", "--aot-inspect", "ir"],
            &["in.js", "--emit-obj", "ir/0.json", "--aot-inspect", "ir"],
            &[
                "in.js",
                "--emit-obj",
                "in.o",
                "--aot-inspect",
                "ir",
                "--aot-inspect",
                "ir2",
            ],
        ] {
            assert!(
                arguments(args.iter().map(OsString::from)).is_err(),
                "{args:?}"
            );
        }
    }

    #[test]
    fn inspect_matches_the_actual_object_and_preserves_the_previous_bundle() {
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let dir =
            std::env::temp_dir().join(format!("ibex-inspect-test-{}", getrandom::u64().unwrap()));
        fs::create_dir(&dir).unwrap();
        let _cleanup = Cleanup(dir.clone());
        let input = dir.join("test.js");
        let obj = dir.join("test.o");
        let ibc = dir.join("test.ibc");
        let selection = dir.join("pick.json");
        let bundle = dir.join("ir");
        fs::write(
            &input,
            r#"
            function calc(f,x,y){return f(x,y)}
            function total(n){let r=0;while(n>0){r+=n;n--}return r}
            function countAscii(s) {
                const size=s.length;
                let n=0, i=0;
                while(i<size) {
                    let v=s.charCodeAt(i++);
                    if((v & 0xffffff80)===0) { n++; continue }
                    if(v>127) n+=2;
                }
                return n
            }
            function notSelected(x){return x+1}
        "#,
        )
        .unwrap();
        fs::write(&selection, r#"["calc","countAscii","total"]"#).unwrap();
        let mut args = vec![
            input.into_os_string(),
            "--script".into(),
            "--emit-obj".into(),
            obj.clone().into_os_string(),
            "-o".into(),
            ibc.clone().into_os_string(),
            "--aot-select".into(),
            selection.into_os_string(),
            "--aot-unit".into(),
            "inspect".into(),
            "--apple-target".into(),
            "macos:14.0".into(),
        ];
        let invoke = |argv: &[OsString]| run(arguments(argv.iter().cloned()).unwrap().unwrap());
        if !ibex_ssa::BLOCK_PROFILES {
            // Feature unification with the JIT selects the extended helper
            // table. Reject the app-linked ABI before publishing an object.
            let error = invoke(&args).unwrap_err();
            assert!(error.message.contains("without the ibex-ssa/jit feature"));
            assert!(!obj.exists() && !bundle.exists());
            return;
        }
        invoke(&args).unwrap();
        let ordinary = fs::read(&obj).unwrap();
        args.extend(["--aot-inspect".into(), bundle.clone().into_os_string()]);
        invoke(&args).unwrap();
        assert_eq!(fs::read(&obj).unwrap(), ordinary);

        let read = |file: &str| -> Value {
            serde_json::from_slice(&fs::read(bundle.join(file)).unwrap()).unwrap()
        };
        let index = read("index.json");
        assert_eq!(index["objectSha256"], sha256_hex_bytes(&ordinary));
        assert_eq!(
            index["ibcSha256"],
            sha256_hex_bytes(&fs::read(&ibc).unwrap())
        );
        let mut emitted = 0;
        for row in index["functions"].as_array().unwrap() {
            let file = format!("{}.json", row["fnId"]);
            if row["emitted"] != true {
                assert!(!bundle.join(file).exists());
                continue;
            }
            emitted += 1;
            let f = read(&file);
            assert_eq!(f["name"], row["name"]);
            assert_eq!(f["fnId"], row["fnId"]);
            assert_eq!(f["textBytes"], row["textBytes"]);
            assert_eq!(
                f["textBytes"],
                f["hotBytes"].as_u64().unwrap() + f["coldBytes"].as_u64().unwrap()
            );
            if f["name"] == "countAscii" {
                assert_eq!(f["kind"], "ascii_scan");
                assert_eq!(f["blocks"], json!([]));
                assert!(f["lir"].is_null());
                assert_eq!(f["bytecode"][0]["opcode"], "GetLength");
            } else if f["name"] == "total" {
                let blocks = f["blocks"].as_array().unwrap();
                let back = blocks
                    .iter()
                    .flat_map(|b| b["edges"].as_array().unwrap())
                    .find(|e| e["backedge"] == true)
                    .unwrap();
                let head = &blocks[back["target"].as_u64().unwrap() as usize];
                assert_eq!(
                    back["args"].as_array().unwrap().len(),
                    head["params"].as_array().unwrap().len()
                );
            } else {
                assert_eq!(f["name"], "calc");
                assert_eq!(f["kind"], "ssa");
                assert_eq!(f["bytecode"][0]["opcode"], "Call2");
                assert_eq!(f["bytecode"][1]["pc"], 5);
                let block = &f["blocks"][0];
                assert!(block["term"].as_str().unwrap().starts_with("Return("));
                let call = block["insts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|i| i["op"].as_str().unwrap().starts_with("Call {"))
                    .unwrap();
                let map = &f["recovery"][call["map"].as_u64().unwrap() as usize];
                assert_eq!(map["pc"], 0);
                assert_eq!(map["referenced"], true);
                assert_eq!(call["pc"], 0);
                let exit = f["exits"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|e| e["kind"] == "call")
                    .unwrap();
                assert_eq!(exit["map"], map["id"]);
                assert_eq!(exit["afterCall"], 5);
                assert!(exit["destination"].is_number());
                assert_eq!(
                    exit["recipes"].as_array().unwrap().len(),
                    map["regs"].as_array().unwrap().len()
                );
                for reg in 0..3 {
                    let source = map["regs"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|v| v["reg"] == reg)
                        .unwrap();
                    assert!(source["loc"].is_string());
                    assert!(call["uses"].as_array().unwrap().contains(&source["val"]));
                }
            }
        }
        assert_eq!(emitted, 3);
        fs::write(&obj, b"previous output").unwrap();
        assert!(
            invoke(&args)
                .unwrap_err()
                .message
                .contains("already exists")
        );
        assert_eq!(read("index.json"), index);
        assert_eq!(fs::read(&obj).unwrap(), b"previous output");

        let failed = dir.join("failed");
        *args.last_mut().unwrap() = failed.clone().into_os_string();
        // Object write fails after all three functions have been serialized.
        args[3] = dir.clone().into_os_string();
        assert!(invoke(&args).is_err());
        assert!(!failed.exists());
        assert!(fs::read_dir(&dir).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".ibex-inspect-")
        }));
    }
}
