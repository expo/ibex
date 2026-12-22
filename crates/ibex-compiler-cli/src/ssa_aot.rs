//! @ref LLP 0037#7-stage-s--ssa-aot-bring-up-by-2027-01-15 — selection and SSA refusals

use crate::aot_report::{InlinedCall, Loop, Report};
use ibex_aot::{PgoFeedback, SelectionManifest, select::selection_weights};
use ibex_bc::ModuleView;
use ibex_ssa::{
    CompileConfig, CompileError,
    arch::{CompiledCode, TargetArch},
    build::BuildError,
    driver_obj::ObjFormat,
    hir::Terminator,
    snapshot::FeedbackSnapshot,
};
use ibex_vm::abi::AotEditRow;

mod regions;

mod program;

pub fn compile(
    view: &ModuleView<'_>,
    format: ObjFormat,
    manifest: Option<&SelectionManifest>,
    budget_kb: Option<u64>,
    feedback: Option<&PgoFeedback>,
    inspect: Option<&crate::aot_inspect::Bundle>,
    emit: impl Fn(&[CompiledCode], &[AotEditRow]) -> Result<(Vec<u8>, usize), String>,
) -> Result<(Vec<u8>, Report), String> {
    let target = match format {
        ObjFormat::Elf64X86_64 => TargetArch::X86_64,
        ObjFormat::MachOAarch64 | ObjFormat::Elf64Aarch64 => TargetArch::Aarch64,
    };
    let options = crate::aot_inspect::BlockOptions::read(view, format, budget_kb, inspect)?;
    let count_blocks = options.count_blocks;
    let profile = options.ssa_profile();
    let mut report = Report::new(view, "ssa", "native")?;
    let program = program::prepare(view, feedback, &mut report)?;
    if program.as_ref().is_some_and(program::Plan::enabled)
        && (target != TargetArch::Aarch64 || count_blocks || profile.is_some())
    {
        return Err("Ibex4 frame lowering requires uninstrumented arm64 output".into());
    }
    let (weights, unmatched) = if manifest.is_none() && budget_kb.is_none() {
        (vec![1; report.functions.len()], Vec::new())
    } else {
        selection_weights(view, manifest)?
    };
    report.unmatched_selectors = unmatched;
    report.budget_bytes = budget_kb.map(|k| k.saturating_mul(1024));
    // Both object writers place each body and the trailing shim on 16-byte
    // boundaries. Charge the shim and shared stubs once, then check actual output.
    let mut remaining = if let Some(cap) = report.budget_bytes {
        let (_, fixed) = emit(&[], &[])?;
        cap.checked_sub(fixed as u64).ok_or_else(|| {
            format!("AOT __TEXT budget exceeded: SSA entry and helpers require {fixed} bytes, budget {cap}")
        })?
    } else {
        u64::MAX
    };

    let mut order: Vec<_> = (0..weights.len()).collect();
    if report.budget_bytes.is_some() {
        order.sort_unstable_by_key(|&i| (std::cmp::Reverse(weights[i]), i));
    }
    let mut compiled = Vec::new();
    let mut rows = Vec::new();
    let mut resumes = Vec::new();
    let predictions = if target == TargetArch::Aarch64
        && std::env::var_os("IBEX_AOT_NO_ARM_PREDICATES").is_none()
    {
        let selected = order
            .iter()
            .filter(|&&i| weights[i] > 0)
            .map(|&i| i as u32)
            .collect();
        ibex_aot::predicted_captures(view, &selected)
    } else {
        Default::default()
    };
    // @ref LLP 0037.000#33 — an edge profile guides guarded calls. Only
    // an explicit selection can override the VM's forwarded reader.
    let forwarded = if format == ObjFormat::MachOAarch64 && manifest.is_none() {
        ibex_vm::modules_rt::forwarded_indices(view)
    } else {
        Vec::new()
    };
    for i in order {
        let f = &mut report.functions[i];
        f.emitted = Some(false);
        f.aot_compiled = Some(false);
        f.text_bytes = Some(0);
        if weights[i] == 0 {
            f.reason = Some("not_selected".into());
            continue;
        }
        if let Some(image) = program.as_ref().and_then(|p| p.try_body(f)) {
            let code = image.code;
            if f.admit_body(code.bytes.len(), &mut remaining) {
                let kind = "ibex4";
                f.native_regions.push(Loop { kind, pc: 0 });
                for (pc, callee_fn_id) in image.inlined {
                    f.inlined_calls.push(InlinedCall { pc: pc as u32, callee_fn_id });
                }
                if let Some(bundle) = inspect {
                    bundle.write_function(view, &code, kind, None, &[])?;
                }
                compiled.push(code);
            }
            continue;
        }
        if format == ObjFormat::MachOAarch64
            && let Some((kind, code)) = ibex_ssa::arch::arm64_string_entry(view, f.fn_id)
        {
            if f.admit_body(code.bytes.len(), &mut remaining) {
                f.native_regions.push(Loop { kind, pc: 0 });
                f.exit_pcs.push(0);
                if let Some(bundle) = inspect {
                    bundle.write_function(view, &code, kind, None, &[])?;
                }
                compiled.push(code);
            }
            continue;
        }
        let snap = feedback
            .map(|pgo| FeedbackSnapshot::from_pgo(f.fn_id, pgo))
            .unwrap_or_default();
        let cfg = CompileConfig {
            target,
            // A build host's CPU features say nothing about the target device.
            aarch64_jscvt: false,
            count_blocks,
            // Only explicit selection bypasses entry profitability.
            // Keep the SSA size and correctness checks in every mode.
            build: ibex_ssa::build::BuildConfig {
                skip_profitability: manifest.is_some(),
                predict_unary_builtins: target == TargetArch::Aarch64,
                aot_captures: predictions
                    .range((f.fn_id, 0)..=(f.fn_id, u8::MAX))
                    .map(|(&(_, index), &id)| (index, id))
                    .collect(),
                ..Default::default()
            },
            ..CompileConfig::default()
        };
        let trial = profile.map(|_| cfg.clone());
        match ibex_ssa::compile_function_detailed(view, f.fn_id, &snap, cfg) {
            Ok((hir, lir, code)) => {
                if forwarded.binary_search(&f.fn_id).is_ok() {
                    f.eligible = Some(true);
                    f.reason = Some("vm_forwarded_index".into());
                    continue;
                }
                if count_blocks && code.block_calls().len() != hir.blocks.len() {
                    return Err(format!("missing SSA block probes for fn#{}", f.fn_id));
                }
                // @ref LLP 0037.000#21 — trial only after normal admission.
                // Keep the full version on a failed proof or a larger body.
                let (hir, lir, code) = if let (Some(profile), Some(mut cfg)) = (profile, trial)
                    && lir.record_predicate().is_none()
                    && let Some(pc) = profile.return_pc(&hir)
                    && let Ok(candidate) = {
                        cfg.build.skip_profitability = true;
                        cfg.build.aot_return_pc = Some(pc);
                        cfg.verify_always = true;
                        ibex_ssa::compile_function_detailed(view, f.fn_id, &snap, cfg)
                    }
                    && candidate.2.bytes.len() < code.bytes.len()
                    && matches!(candidate.0.blocks.as_slice(), [_, _, cold]
                        if matches!(cold.term, Terminator::Deopt { .. }))
                {
                    f.native_regions.push(Loop { kind: "profiled_return", pc: pc as usize });
                    candidate
                } else if let Some(profile) = profile
                    && let Some(p) = profile.placement(&hir)
                    && let Ok(placed) = ibex_ssa::arch::aarch64::emit_with_profile(
                        &hir, &lir, false, &p.visits, &p.flows)
                    && placed.bytes.len() <= code.bytes.len() && placed.bytes != code.bytes
                {
                    let kind = if p.visits.is_empty() { "profiled_select" } else { "profiled_layout" };
                    f.native_regions.push(Loop { kind, pc: 0 });
                    (hir, lir, placed)
                } else {
                    (hir, lir, code)
                };
                // @ref LLP 0037.000#24 — the machine profile names the ordinary emitted body.
                let (code, fragments) = options.machine_body(&hir, &lir, code)?;
                if !fragments.is_empty() && code.block_calls().is_empty() {
                    f.native_regions.push(Loop { kind: "profiled_machine", pc: 0 });
                }
                if !f.admit_body(code.bytes.len(), &mut remaining) {
                    continue;
                }
                for (pc, kind) in hir.profiled_leaf_regions(&lir) {
                    f.native_regions.push(Loop { kind, pc: pc as usize });
                }
                if format == ObjFormat::MachOAarch64 && let Some(row) = hir.profiled_field_resume(view, &lir) {
                    resumes.push(row);
                }
                if let Some(predicate) = lir.record_predicate() {
                    f.native_regions.push(Loop {
                        kind: "record_predicate",
                        pc: predicate.retry_pc as usize,
                    });
                }
                if let Some(bundle) = inspect {
                    bundle.write_function(view, &code, "ssa", Some((&hir, &lir)), &fragments)?;
                }
                compiled.push(code);
                for (pc, callee_fn_id) in
                    hir.inlined_predicates().chain(hir.profiled_leaf_calls())
                {
                    f.inlined_calls.push(InlinedCall { pc, callee_fn_id });
                }
                f.declined_ops = hir
                    .declined_ops
                    .iter()
                    .map(|op| format!("{op:?}"))
                    .collect();
                for block in &hir.blocks {
                    if let Terminator::Deopt { deopt } = block.term {
                        f.exit_pcs.push(hir.deopts[deopt as usize].bc_pc);
                    }
                }
            }
            Err(e) => {
                f.eligible = Some(false);
                f.reason = Some(e.to_string());
                if !matches!(e, CompileError::Build(BuildError::NotWorthCompiling)) {
                    continue;
                }
            }
        }
        // @ref LLP 0037.000#recover-speed-inside-the-same-call — bytecode
        // can reach a proven loop even if its entry was unprofitable.
        if format == ObjFormat::MachOAarch64
            && let Some((kind, row)) = regions::find(view, f.fn_id)
        {
            f.native_regions.push(Loop { kind, pc: row.pc as usize });
            rows.push(row);
        }
    }

    compiled.sort_unstable_by_key(|f| f.fn_id);
    // @ref LLP 0037.000#29 — only bind a pair that survived final selection.
    for (row, target) in resumes {
        if report.functions[target as usize].selected && !rows.iter().any(|r| r.fn_id == row.fn_id) {
            report.functions[row.fn_id as usize].native_regions.push(Loop {
                kind: "profiled_field_resume", pc: row.pc as usize,
            });
            rows.push(row);
        }
    }
    rows.sort_unstable_by_key(|row| row.fn_id);
    let (obj, text) = emit(&compiled, &rows)?;
    let total = text as u64;
    if let Some(cap) = report.budget_bytes
        && total > cap
    {
        return Err(format!(
            "AOT __TEXT budget exceeded: emitted {total} bytes, budget {cap}"
        ));
    }
    let bodies: u64 = compiled.iter().map(|f| f.bytes.len() as u64).sum();
    report.total_text_bytes = Some(total);
    report.other_text_bytes = Some(total.checked_sub(bodies).ok_or("invalid SSA text size")?);
    Ok((obj, report))
}

#[cfg(all(test, target_os = "macos", target_arch = "aarch64"))]
mod field_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use ibex_aot::parse_selection_manifest;
    use ibex_compile::{CompileOptions, compile_source};
    use ibex_ssa::driver_obj::emit_standalone_object_with_regions;

    pub(super) fn script(src: &str) -> Vec<u8> {
        compile_source(
            src,
            &CompileOptions {
                filename: "pair.js".to_owned(),
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap()
    }

    // @ref LLP 0037.000#18 — a sample records the last byte of Call2.
    pub(super) fn callback_site(view: &ModuleView<'_>, caller: u32) -> (u32, u32) {
        let m = view.function_meta(caller).unwrap();
        let body = ibex_bc::decode::decode_all(view.function_code(&m).unwrap()).unwrap();
        let call = body
            .iter()
            .find(|i| matches!(i.op, ibex_bc::decode::DecodedOp::Call2 { .. }))
            .unwrap();
        (call.pc as u32, (call.pc + call.len - 1) as u32)
    }

    #[test]
    fn sampled_call_uses_the_last_byte_and_reports_the_start_pc() {
        let bytes =
            script("function apply2(f,x,y){return f(x,y)} function multiply(x,y){return x*y}");
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let (caller, target) = (1, 2);
        let (site, last) = callback_site(&view, caller);
        let manifest = parse_selection_manifest(r#"["apply2"]"#).unwrap();
        for (pc, callee) in [
            (last, target),
            (last + 1, target),
            (last - 1, target),
            (u32::MAX, target),
            (last, caller),
            (last, view.header.num_functions),
        ] {
            let feedback =
                ibex_aot::parse_pgo_feedback(&format!("call {caller} {pc} {callee} 2\n")).unwrap();
            let snap = FeedbackSnapshot::from_pgo(caller, &feedback);
            assert!(snap.mono_callees.is_empty());
            assert!(!snap.profile_calls.contains_key(&0));
            assert_eq!(
                feedback.mono_callee(caller, site as usize, (last + 1 - site) as usize),
                snap.profile_calls.get(&(last + 1)).copied()
            );
            let (_, report) = compile(
                &view,
                ObjFormat::MachOAarch64,
                Some(&manifest),
                None,
                Some(&feedback),
                None,
                |code, _| Ok((vec![], code.iter().map(|c| c.bytes.len()).sum())),
            )
            .unwrap();
            let f = &report.functions[caller as usize];
            assert!(f.selected);
            let expect = ibex_ssa::BLOCK_PROFILES && pc == last
                && callee == target
                && std::env::var_os("IBEX_AOT_NO_ARM_PROFILE_CALLS").is_none();
            let calls: Vec<_> = f
                .inlined_calls
                .iter()
                .map(|c| (c.pc, c.callee_fn_id))
                .collect();
            assert_eq!(calls, if expect { vec![(site, target)] } else { vec![] });
        }
    }

    const PAIR: &str = "function inc(x){return x+1}\nfunction dec(x){return x-1}\ninc(dec(3))";

    #[test]
    fn apple_default_defers_only_predicted_forwarded_readers() {
        let bytes = script(
            r#"
            function setup() {
                "use strict";
                function lookup(i) { return this[i < 0 ? this.length + i : i]; }
                const choices = [lookup];
                function choose() {
                    if (Array.isArray(this) || typeof this === "string") return choices[0];
                }
                const wrap = (key, select) => (flag, value, ...args) =>
                    flag | 1 && value == null ? undefined : (select.call(value) ?? value[key]).apply(value, args);
                let fn = wrap("at", choose);
                class Item { get item() { return fn(0, this.values, -1); } }
                const c = new Item();
                fn = wrap("at", choose);
                return c;
            }
            function separate(i) { return this[i < 0 ? this.length + i : i]; }
            setup();
        "#,
        );
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let explicit = parse_selection_manifest(r#"["lookup","separate"]"#).unwrap();
        let empty = PgoFeedback::default();
        for (format, manifest, feedback, defer) in [
            (ObjFormat::MachOAarch64, None, None, true),
            (ObjFormat::MachOAarch64, None, Some(&empty), true),
            (ObjFormat::MachOAarch64, Some(&explicit), Some(&empty), false),
            (ObjFormat::MachOAarch64, Some(&explicit), None, false),
            (ObjFormat::Elf64Aarch64, None, None, false),
        ] {
            let (_, report) = compile(&view, format, manifest, None, feedback, None, |code, _| {
                Ok((vec![], code.iter().map(|c| c.bytes.len()).sum()))
            })
            .unwrap();
            let named = |name: &str| {
                report
                    .functions
                    .iter()
                    .find(|row| {
                        let meta = view.function_meta(row.fn_id).unwrap();
                        view.string_to_rust(meta.name_str).as_deref() == Some(name)
                    })
                    .unwrap()
            };
            assert!(named("separate").selected);
            let lookup = named("lookup");
            let reason = defer.then_some("vm_forwarded_index");
            assert_eq!(lookup.reason.as_deref(), reason);
            assert_eq!(lookup.selected, !defer);
        }
    }

    #[test]
    fn edit_row_can_run_without_an_apple_entry() {
        // Delete at the entry exits before the loop, defeating entry profitability.
        let src = include_str!("../../ibex-aot/tests/fixtures/edit_distance_row.js");
        let bytes = script(&src.replace("for (let j", "delete matrix.extra; for (let j"));
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let (id, candidate) = (0..view.header.num_functions)
            .find_map(|id| ibex_aot::edit_distance::find(&view, id).map(|row| (id, row)))
            .unwrap();
        let apple = ObjFormat::MachOAarch64;
        let (_, report) = compile(&view, apple, None, None, None, None, |code, rows| {
            assert!(!code.iter().any(|c| c.fn_id == id));
            assert_eq!(rows.len(), 1);
            assert_eq!((rows[0].fn_id, rows[0].pc), (id, candidate.pc));
            emit_standalone_object_with_regions(
                apple,
                &bytes,
                view.header.num_functions as usize,
                code,
                rows,
            )
        })
        .unwrap();
        let json = serde_json::to_value(report).unwrap();
        let f = &json["functions"][id as usize];
        assert_eq!(f["name"], "update");
        assert_eq!(f["emitted"], false);
        assert_eq!(f["textBytes"], 0);
        assert!(f["reason"].as_str().unwrap().contains("NotWorthCompiling"));
        assert_eq!(
            f["nativeRegions"],
            serde_json::json!([
                {"kind": "byte_edit_distance_row", "pc": candidate.pc}
            ])
        );

        let include = parse_selection_manifest(r#"["update"]"#).unwrap();
        let (_, direct) = compile(&view, apple, Some(&include), None, None, None, |code, rows| {
            assert!(code.iter().any(|c| c.fn_id == id));
            assert_eq!(rows.len(), 1);
            emit_standalone_object_with_regions(
                apple,
                &bytes,
                view.header.num_functions as usize,
                code,
                rows,
            )
        })
        .unwrap();
        assert_eq!(direct.functions[id as usize].emitted, Some(true));
        assert_eq!(direct.functions[id as usize].native_regions.len(), 1);
        let exclude = parse_selection_manifest(r#"["missing"]"#).unwrap();
        for (format, manifest, budget, reason) in [
            (apple, &exclude, None, Some("not_selected")),
            (apple, &include, Some(0), Some("text_budget")),
            (ObjFormat::Elf64Aarch64, &include, None, None),
        ] {
            let (_, report) = compile(&view, format, Some(manifest), budget, None, None, |code, rows| {
                assert!(rows.is_empty());
                Ok((vec![], code.iter().map(|c| c.bytes.len()).sum()))
            })
            .unwrap();
            let f = &report.functions[id as usize];
            assert_eq!(f.reason.as_deref(), reason);
            assert!(f.native_regions.is_empty());
        }
    }

    const CODECS: &str = r#"
            let byteLimit=16;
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
            function copyAscii(s,a,start) {
                const size=s.length;
                let n=start, i=0;
                while(i<size) {
                    let v=s.charCodeAt(i++);
                    if((v & 0xffffff80)===0) { a[n++]=v; continue }
                    a[n++]=0
                }
            }
            function decodeUnits(input,pos,len) {
                let i=pos;
                const end=i+len, out=[];
                let text="";
                while(i<end) {
                    const x=input[i++];
                    if((x & 128)===0) out.push(x);
                    else out.push(63);
                    if(out.length>=byteLimit) {
                        text+=String.fromCharCode(...out);
                        out.length=0
                    }
                }
                if(out.length>0) text+=String.fromCharCode(...out);
                return text
            }
            const codec={countAscii,copyAscii,decodeUnits};
    "#;

    #[test]
    fn arm64_string_entries_require_the_entire_fast_path() {
        let selected = |src: &str| {
            let bytes = script(&format!("{src} globalThis.codec=codec"));
            let view = ibex_bc::verify_module_header(&bytes).unwrap();
            let mut kinds: Vec<_> = (0..view.header.num_functions)
                .filter_map(|id| ibex_ssa::arch::arm64_string_entry(&view, id))
                .map(|(kind, code)| {
                    assert_eq!(code.arch, TargetArch::Aarch64);
                    assert_eq!(code.num_root_slots, 0);
                    kind
                })
                .collect();
            kinds.sort_unstable();
            kinds
        };
        assert_eq!(
            selected(CODECS),
            ["ascii_scan", "ascii_scan", "byte_string"]
        );
        let different = CODECS
            .replace("n++; continue", "n+=2; continue")
            .replace("a[n++]=v", "a[n++]=v+1")
            .replace("out.push(x)", "out.push(x+1)");
        assert!(selected(&different).is_empty());
    }

    // @ref LLP 0037.000#give-the-agent-a-small-failing-case — identical bytecode, different entry tables.
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[test]
    #[ignore = "requires clang and IBEX_AOT_RT_LIB built with aot-census"]
    fn linked_arm64_calls_preserve_effects_and_fuel() {
        use std::{fs, process::Command};
        let rt = std::env::var_os("IBEX_AOT_RT_LIB").expect("set IBEX_AOT_RT_LIB");
        let bytes = script(&[
            r#"
            function multiply(x,y) { return x*y; }
            function apply2(f,x,y) { return f(x,y); }
            function plus(x,y) { return x+y; }
            {
                let effects = 0;
                for(let j=0;j<16;j++) if(apply2(multiply,j,2)!==j*2) throw "hit";
                if(!Object.is(apply2(multiply,-0,2), -0)) throw "zero";
                if(!Number.isNaN(apply2(multiply,Infinity,0))) throw "NaN";
                if(apply2(plus,8,3)!==11) throw "changed";
                if(apply2((x,y)=>{++effects; return x-y},8,3)!==5 || effects!==1) throw "miss";
                const arg = {valueOf(){ ++effects; return 9; }};
                if(apply2(multiply,arg,2)!==18 || effects!==2) throw "coercion";
            }
            class Stepper {
                walkUntil(limit, stride, i = 0) {
                    const start = i;
                    let next;
                    while ((next = this.advance(i, limit, stride)) >= 0 &&
                           next !== i && next !== start) i = next;
                    return next;
                }
                advance(i, limit, stride) { return i < limit ? i + stride : i; }
            }
            {
                const walker = new Stepper();
                for (let j = 0; j < 8; j++) {
                    if (walker.walkUntil(9, 2) !== 10) throw "loop arguments";
                }
                Stepper.prototype.advance = function(i) {
                    Stepper.prototype.advance = function(j) { return j; };
                    return i + 3;
                };
                if (walker.walkUntil(8, 1) !== 3) throw "prototype changed";
                let reads = 0;
                Object.defineProperty(Stepper.prototype, "advance", {
                    get() { ++reads; return function(i) { return i === 0 ? 1 : -1; }; }
                });
                if (walker.walkUntil(7, 1) !== -1 || reads !== 2) throw "method getter";
            }
            function gather(ids, data, links, start, count) {
                let i = start, sum = 0;
                do {
                    const t = ids[i];
                    if (i % 3 === 2) sum += 100;
                    sum += (data[t*2]-1) * (data[t*2+1]-3);
                    if (--count === 0) break;
                    i = links[i];
                } while (i !== -1);
                return sum;
            }
            function remainders(ids, data, links, start, count) {
                let i = start, sum = 0;
                do {
                    const t = ids[i];
                    sum += data[t*2] % data[t*2+1];
                    if (--count === 0) break;
                    i = links[i];
                } while (i !== -1);
                return sum;
            }
            {
                const ids = new Uint32Array([1,0]);
                const data = new Float64Array([0,2,5,7,11]).subarray(1);
                const links = new Int32Array([1,-1]);
                if (gather(ids,data,links,-0,3) !== 50) throw "gather";
                if (gather(new Uint32Array([0,1,0]),data,links,2,1) !== 102)
                    throw "index remainder";
                let reads = 0;
                const side = {get 0() { ++reads; return -1; }};
                if (gather(ids,data,side,0,1) !== 48 || reads) throw "cold read";
                if (gather(ids,data,side,0,3) !== 48 || reads !== 1) throw "link exit";
                if (gather(ids,[2,5,7,11],links,0,3) !== 50) throw "changed type";
                const huge = new Uint32Array([0x80000000]);
                if (!Number.isNaN(gather(huge,data,links,0,1))) throw "wrapped offset";
                if (!Number.isNaN(gather(ids,data.subarray(0,3),links,0,1))) throw "partial record";
                if (!Number.isNaN(gather(ids,data,links,0.5,1))) throw "fraction";
                if (remainders(ids,data,links,0,3) !== 9) throw "remainder";
                const bits = new Uint32Array(data.buffer);
                for (const j of [2,3]) {
                    data[2] = 7; data[3] = 11;
                    bits[2*j+3] = 0xffff0000;
                    if (!Number.isNaN(remainders(ids,data,links,0,1))) throw "NaN tag";
                }
                data.buffer.transfer();
                if (!Number.isNaN(gather(ids,data,links,0,1))) throw "detached table";
            }
            function sameFields(o) { return o.left === o.right; }
            function fourViews(a,b,c,d,i) {
                let sum = 0;
                for (let j = 0; j < 3; ++j)
                    sum = sum + (a[i] - b[i]) + (c[i] - d[i]);
                return sum;
            }
            function across(a,b,i,f) {
                let x = 0;
                for (let j = 0; j < 3; ++j) {
                    x += a[i] - b[i];
                    f(j);
                    x += a[i] - b[i];
                }
                return x;
            }
            {
                const eqRow = {left: 1, right: 1};
                const shared = {};
                for (const v of [1, 0.25, false, null, undefined, shared, "abc", 17n, Symbol("key")]) {
                    eqRow.left = eqRow.right = v;
                    if (!sameFields(eqRow)) throw "missed own value";
                }
                eqRow.left = 0; eqRow.right = -0;
                if (!sameFields(eqRow)) throw "signed zero";
                eqRow.left = eqRow.right = NaN;
                if (sameFields(eqRow)) throw "NaN identity";
                eqRow.left = "b".repeat(500); eqRow.right = "bb".repeat(250);
                if (!sameFields(eqRow)) throw "string content";
                const inherited = Object.create({right: 7});
                inherited.left = 7;
                if (!sameFields(inherited)) throw "inherited";
                let seenFields = 0;
                Object.defineProperty(eqRow, "left", {get() {
                    ++seenFields;
                    if (seenFields === 1) eqRow.right = 21;
                    return 21;
                }});
                if (!sameFields(eqRow) || seenFields !== 1) throw "getter ordering";
                Object.defineProperty(eqRow, "right", {get() { ++seenFields; throw 33; }});
                try { sameFields(eqRow); throw 0; } catch (e) { if (e !== 33 || seenFields !== 3) throw e; }
                const signed = new Int32Array([0, -2147483648, -5]).subarray(1);
                const wide = new Uint32Array([4294967295, 1]);
                const frac = new Float64Array([1.5, NaN]);
                const bytes = new Uint8Array([3,4]);
                if (fourViews(signed,wide,frac,bytes,-0) !== 3*(-2147483648-4294967295+1.5-3))
                    throw "signed view";
                if (!Number.isNaN(fourViews(signed,wide,frac,bytes,1))) throw "view NaN";
                if (!Number.isNaN(fourViews(signed,wide,frac,bytes,4))) throw "bounds";
                let reads4 = 0;
                const side = {get 0() { ++reads4; signed[0] = reads4; return 10; }};
                if (fourViews(side,signed,frac,bytes,0) !== 19.5 || reads4 !== 3) throw "side effect";
                const moving = new Int32Array([5]);
                const one = new Uint32Array([1]);
                if (across(moving,one,0,() => { moving[0]++; }) !== 33) throw "stale element";
                let calls = 0, moved;
                const detached = across(moving,one,0,j => {
                    ++calls;
                    if (j === 1) moved = new Int32Array(moving.buffer.transfer());
                });
                if (!Number.isNaN(detached) || calls !== 3 || moved[0] !== 8)
                    throw "stale backing or repeated effect";
            }
            function caller(f,row) { return (f(row) + row.price)*3 }
            function mutate(row) { row.price+=2; if(row.price>170) throw row.price; return row.price+3 }
            function eight(f,x) { return x+f(x,2,3,4,5,6,7,8) }
            function add(a,b,c,d,e,f,g,h) { return a+b+c+d+e+f+g+h }
            function scale(x) { return Math.log(x)+Math.log(x+1) }
            let total=0, hits=0, row={price:0};
            for(let i=1;i<=100;i++){
                try { total+=caller(mutate,row) } catch(e) { total-=e }
                total+=eight(add,i)+scale(i)
            }
            total+=scale({valueOf(){hits++; return 2}});
        "#,
            // Run before installing the log accessor. Converting Math to a
            // dictionary must correctly defeat the row's own-property guards.
            include_str!("../../ibex-aot/tests/fixtures/edit_distance_row.js"),
            CODECS,
            r#"
            const raw=new Uint8Array([9,8,0,0,0,0,0,255,7]), span=raw.subarray(1,8);
            for(let k=0;k<6;k++) {
                codec.copyAscii("ABCDE",span,1);
                if(codec.countAscii("ABCDE")!==5 || codec.decodeUnits(span,1,5)!=="ABCDE")
                    throw "ASCII round trip"
            }
            if(codec.countAscii("ø")!==2 || codec.decodeUnits(span,6,2)!=="?\0")
                throw "non-ASCII or short input";
            codec.copyAscii("ø",span,0);
            codec.copyAscii("xy",span,6);
            if(raw[0]!==9 || raw[1]!==0 || raw[7]!==120 || raw[8]!==7) throw "view bounds";
            let limitChecks=0;
            byteLimit={valueOf(){ limitChecks++; return 2 }};
            if(codec.decodeUnits(span,1,5)!=="ABCDE" || limitChecks!==5) throw "chunk limit";
            byteLimit=16;
            const fromCode=String.fromCharCode, charCode=String.prototype.charCodeAt;
            String.fromCharCode=(...xs)=>"len="+xs.length;
            if(codec.decodeUnits(span,1,5)!=="len=5") throw "replaced fromCharCode";
            String.fromCharCode=fromCode;
            String.prototype.charCodeAt=()=>255;
            codec.copyAscii("A",span,1);
            if(codec.countAscii("A")!==2 || span[1]!==0) throw "replaced charCodeAt";
            String.prototype.charCodeAt=charCode;
            function makePosition(x,y){return {column:x-0,line:y-0}}
            const locations={makePosition};
            let lastPosition;
            for (const x of [2,3,-1,268435455,-268435456,0,-0,0.5,NaN,Infinity,268435456,-268435457]) {
                const pos=locations.makePosition(x,7);
                const rev=locations.makePosition(3,x);
                if (!Object.is(pos.column,x) || pos.line!==7 || rev.column!==3 || !Object.is(rev.line,x))
                    throw "number packing";
                if (Object.getPrototypeOf(pos)!==Object.prototype || Object.keys(pos).join()!=="column,line")
                    throw "shape";
                pos.extra=x;
                if (!Object.is(pos.extra,x) || pos===lastPosition || "extra" in rev)
                    throw "mutation";
                lastPosition=pos;
            }
            function readUnit(s,i) { return s.charCodeAt(i) }
            const textOps={readUnit};
            let reads=0;
            for (let i=0;i<6;i++) {
                if (textOps.readUnit("abc",1)!==98 || textOps.readUnit("ø😀",2)!==0xde00 ||
                    textOps.readUnit("abc",1.7)!==98 || textOps.readUnit("ø😀",NaN)!==248 ||
                    !Number.isNaN(textOps.readUnit("",1))) throw "code unit";
            }
            if (textOps.readUnit("ab",{valueOf(){ reads++; return 1 }})!==98 || reads!==1)
                throw "index conversion";
            const readDesc=Object.getOwnPropertyDescriptor(String.prototype,"charCodeAt");
            String.prototype.charCodeAt=function(i){ reads++; return 31+i };
            if (textOps.readUnit("ab",1)!==32 || reads!==2) throw "closure method";
            String.prototype.charCodeAt=readDesc.value.bind("xy");
            if (textOps.readUnit("ab",1)!==121) throw "bound method";
            Object.defineProperty(String.prototype,"charCodeAt",{configurable:true,get(){
                reads++; return readDesc.value
            }});
            if (textOps.readUnit("ab",1)!==98 || reads!==3) throw "method getter";
            Object.defineProperty(String.prototype,"charCodeAt",readDesc);
            function flipPair(t,a,b,x,y){ t[a]=x; t[b]=y; return t[a] }
            function readQuad(t,i,j,k,l){
                const a=t[i], b=t[j], c=t[k], d=t[l];
                return a*2+b*3+c*5+d*7
            }
            function savedSquare(power,x){ return power(x,2) }
            function squares(p,x) {
                let sum = 0;
                for (let i=0; i<3; ++i) sum += p(x-i,2) + p(x-i-1,2);
                return sum;
            }
            const storeCases={flipPair,readQuad,savedSquare,squares};
            const edges=new Int32Array(2), tri=new Uint32Array(edges.buffer);
            if(storeCases.flipPair(tri,0,1,4294967294,3)!==4294967294) throw "unsigned";
            if(storeCases.flipPair(edges,1,0,-1,4)!==-1 || tri[1]!==4294967295) throw "sentinel";
            let conversions=0;
            const next={valueOf(){
                if(edges[0]!==73) throw "first store missing";
                conversions++; edges[0]=77; return 6
            }};
            if(storeCases.flipPair(edges,0,1,73,next)!==77) throw "store replay";
            try {
                storeCases.flipPair(edges,0,1,80,{valueOf(){ conversions++; throw edges[0] }});
                throw "missing throw";
            } catch(e) { if(e!==80) throw e }
            if(conversions!==2 || edges[0]!==80 || edges[1]!==6) throw "partial write";
            const coords=new Float64Array([99,1,2,3,4,99]).subarray(1,5);
            if(storeCases.readQuad(coords,0,1,2,3)!==51) throw "view offset";
            coords[1]=NaN;
            if(!Number.isNaN(storeCases.readQuad(coords,0,1,2,3))) throw "NaN";
            const power=Math.pow;
            Math.pow=(x,e)=>x+e;
            if(storeCases.savedSquare(power,-3)!==9 || storeCases.savedSquare(Math.pow,-3)!==-1)
                throw "saved callee";
            if (storeCases.squares(power,3)!==19 || storeCases.squares(Math.pow,3)!==21)
                throw "wrong repeated callee";
            if (storeCases.squares(power.bind(null,3),3)!==52)
                throw "bound base";
            let squareCalls = 0;
            try {
                storeCases.squares((x,e) => { if (++squareCalls===4) throw x; return x*e; },3);
                throw "missing replacement throw";
            } catch (e) { if (e!==1 || squareCalls!==4) throw e; }
            if (!Number.isNaN(storeCases.squares(power,NaN))) throw "square NaN";
            Math.pow=power;
            function makeVisitor() {
                function closer(a,b,c,d,e,f,g,h) {
                    const x=a-c, y=b-d, z=e-g, w=f-h;
                    return x*x+y*y+(x+y)*(x+y) < z*z+w*w+(z+w)*(z+w)
                }
                function visit(v,i,replacement) {
                    const test = replacement || closer;
                    return test(v[i],v[i+1],v[i+2],v[i+3],v[i+4],v[i+5],v[i+6],v[i+7])
                }
                return { visit, closer }
            }
            const visitor=makeVisitor(), points=new Float64Array([0,0,1,1,0,0,9,9]);
            if(!visitor.visit(points,0)) throw "wrong comparison";
            points[3]=NaN;
            if(visitor.visit(points,0)) throw "unordered comparison";
            if(visitor.visit(points,0,()=>{hits++; return 42})!==42) throw "stale callee";
            const input=[{valueOf(){hits++; return 0}},0,1,1,0,0,9,9];
            if(!visitor.visit(input,0)) throw "wrong coercion";
            const log=Math.log;
            Math.log=n=>{hits++; return n*3};
            total+=scale(4);
            Object.defineProperty(Math,'log',{get(){hits++; return log}});
            total+=scale(2);
            function forward(p, receiver, ...args) { return p.call(receiver).apply(receiver,args) }
            function pick(){ hits++; return access }
            function access(a,b){ hits++; return this.price+a+b }
            function inspect(x){ return Array.isArray(x) ? x[0] : -1 }
            function savedArray(f){ return Array.isArray(f()) }
            for(let i=0;i<32;i++) total+=forward(pick,row,i,1)+inspect([i]);
            Object.defineProperty(access,"apply",{get(){
                hits++; return (o,args)=>o.price+args.length
            }});
            total+=forward(pick,row,1,2,3);
            // @ref LLP 0037.000#19 — both constants are used only on cold exits.
            function coldExit(obj) {
                const a = -0, b = -14;
                if (obj.negative) throw b;
                throw a;
            }
            const cold = {negative: false, coldExit};
            for (let n = 0; n < 8; n++) {
                cold.negative = (n & 1) === 1;
                let caught = false;
                try { cold.coldExit(cold) }
                catch (err) {
                    caught = true;
                    if (!Object.is(err, cold.negative ? -14 : -0)) throw "wrong exit constant";
                }
                if (!caught) throw "lost cold throw";
            }
            // @ref LLP 0037.000#22 — a getter on either arm may change the next read.
            function sameDoc(o,a,b,c) {
                return (o.type===a && o.stop) || (o.type===b && o.pass) || o.type===c;
            }
            {
                const doc={type:1,stop:false,pass:true};
                for(let i=0;i<40;i++){
                    doc.type=i%4;
                    if(sameDoc(doc,1,2,3)!==(i%4>=2)) throw "doc";
                }
                let reads=0;
                const side={type:1,get stop(){reads++;this.type=2;return false},pass:true};
                if(!sameDoc(side,1,2,3) || reads!==1) throw "side read";
                const changing={get type(){return ++reads}};
                if(!sameDoc(changing,0,0,4) || reads!==4) throw "repeated getter";
                const trap=new Proxy({}, {get(){return ++reads}});
                if(!sameDoc(trap,0,0,7) || reads!==7) throw "repeated trap";
            }
            function overlaps(a,b) {
                return a.x <= b.u && a.y <= b.v && b.x >= a.u && b.y >= a.v;
            }
            function outside(a,b) {
                return a.x > b.u || a.y > b.v || b.x < a.u || b.y < a.v;
            }
            function membership(set,key) { return set.has(key); }
            {
                const a = {x:-0,y:-2,u:1,v:3};
                const bs = [
                    {x:2.5,y:3.5,u:1.5,v:2.5},
                    {u:1,x:2.5,y:2,v:4},
                    {y:4,x:2,u:-1,v:4},
                    {v:-3,u:1,x:4,y:5}
                ];
                for (let j=0;j<32;j++) {
                    const b = bs[j % 4];
                    if (overlaps(a,b) !== (j%4 === 0) || outside(a,b) !== (j%4 !== 0))
                        throw "numeric predicate";
                }
                const b = bs[0];
                b.y = NaN;
                if (overlaps(a,b) || outside(a,b)) throw "unordered";
                b.y = Infinity;
                a.x = -536870912;
                if (!overlaps(a,b) || outside(a,b)) throw "boundary";
                a.x = 0;
                let log = "";
                const c = {u:-1, get v(){throw "untaken"}, x:2, y:4};
                if (overlaps(a,c) || !outside(a,c)) throw "short circuit";
                c.u = 2;
                Object.defineProperty(c,"v",{get(){log+="g"; this.x=0; return 4}});
                if (overlaps(a,c) || log!=="g") throw "getter";
                b.x={valueOf(){log+="x";return 2}};
                if (!overlaps(a,b) || log!=="gx") throw "coercion";
                delete b.x;
                if (overlaps(a,b)) throw "deleted";
                const proto = {x:2};
                const child = Object.create(proto);
                child.u = 1; child.v = 2; child.y = 4;
                if (!overlaps(a,child)) throw "prototype";
                const proxy = new Proxy(child, {get(o,k){log+=k;return o[k]}});
                if (!overlaps(a,proxy) || log!=="gxuvxy") throw "proxy";
                const key = {}, set = new Set(["tag",NaN,-0,key]);
                for (let i=0;i<8;i++) {
                    if (!membership(set,"tag") || membership(set,"missing")) throw "membership";
                }
                if (!membership(set,NaN) || !membership(set,+0) || !membership(set,key)
                    || membership(set,{}) || !membership(set,["t","ag"].join(""))) throw "keys";
                set.delete("tag");
                if (membership(set,"tag")) throw "absent";
                set.add("tag");
                if (Array.from(set)[3]!=="tag" || !membership(set,"tag")) throw "order";
                set.has=Set.prototype.has.bind(new Set(["other"]));
                if (membership(set,"tag") || !membership(set,"other")) throw "bound";
                set.has=function (arg) {log+="h";return arg+5};
                if (membership(set,4)!==9 || log!=="gxuvxyh") throw "replacement";
                Object.defineProperty(set,"has",{get(){ log+="a";return Set.prototype.has }});
                if (!membership(set,"tag") || log!=="gxuvxyha") throw "method getter";
                Object.defineProperty(set,"has",{get(){ log+="b";throw 7 }});
                try { membership(set,0); throw "expected getter throw" }
                catch (e) { if(e!==7 || log!=="gxuvxyhab") throw "double getter" }
            }
            const proxy=Proxy.revocable([],{});
            inspect(proxy.proxy);
            proxy.revoke();
            try { inspect(proxy.proxy) } catch(e) { hits++ }
            // @ref LLP 0037.000#22 — lookup precedes argument evaluation.
            {
                const ctor=Array, original=ctor.isArray;
                let observed=0;
                for(let i=0;i<8;i++) if(savedArray(()=>[])!==true) throw "saved";
                if(savedArray(()=>{
                    observed++;
                    ctor.isArray=()=>false;
                    return [];
                })!==true || observed!==1 || inspect([12])!==-1) throw "reloaded";
                let log="";
                ctor.isArray=function(x){log+="c";return this===ctor && x===42};
                if(savedArray(()=>{
                    log+="a";
                    ctor.isArray=original;
                    return 42;
                })!==true || log!=="ac") throw "saved replacement";
                ctor.isArray=original.bind(null,{});
                if(inspect([12])!==-1) throw "bound argument";
                ctor.isArray=original;
                if(inspect(ctor.prototype)!==undefined || inspect("x")!==-1) throw "kind";
                if(inspect(new Proxy(new Proxy([3],{}),{}))!==3) throw "nested";
                let caught=false;
                try { savedArray(()=>{observed++;return proxy.proxy}) }
                catch(e) { caught=true }
                if(!caught || observed!==2) throw "revocation";
                Object.defineProperty(ctor,"isArray",{configurable:true,get(){
                    observed++; return original
                }});
                if(inspect([4])!==4 || inspect([5])!==5 || observed!==4) throw "getter";
                Object.defineProperty(ctor,"isArray",{value:original,writable:true});
                globalThis.Array={isArray(x){observed++;return false}};
                if(inspect([6])!==-1 || observed!==5) throw "rebound";
                Object.defineProperty(globalThis,"Array",{configurable:true,get(){
                    observed++;return ctor
                }});
                if(inspect([7])!==7 || observed!==6) throw "global getter";
                Object.defineProperty(globalThis,"Array",{value:ctor,writable:true});
            }
            Array.isArray=()=>false;
            total+=inspect([2]);
            console.log(total,row.price,hits);
        "#,
        ].concat());
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let dir = std::env::temp_dir().join(format!("ibex-arm64-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let function_id = |name: &str| {
            (0..view.header.num_functions)
                .find(|&id| {
                    let meta = view.function_meta(id).unwrap();
                    view.string_to_rust(meta.name_str).as_deref() == Some(name)
                })
                .unwrap()
        };
        let caller = function_id("apply2");
        let target = function_id("multiply");
        let (site, last) = callback_site(&view, caller);
        let feedback =
            ibex_aot::parse_pgo_feedback(&format!("call {caller} {last} {target} 3\n")).unwrap();
        let profiled = ibex_ssa::BLOCK_PROFILES && std::env::var_os("IBEX_AOT_NO_ARM_PROFILE_CALLS").is_none();
        let build = |name: &str, selection: &str, expected: usize| {
            let manifest = parse_selection_manifest(selection).unwrap();
            let (obj, report) = compile(
                &view,
                ObjFormat::MachOAarch64,
                Some(&manifest),
                None,
                (expected != 0).then_some(&feedback),
                None,
                |code, rows| {
                    emit_standalone_object_with_regions(
                        ObjFormat::MachOAarch64,
                        &bytes,
                        view.header.num_functions as usize,
                        code,
                        rows,
                    )
                },
            )
            .unwrap();
            assert_eq!(
                report.functions.iter().filter(|f| f.selected).count(),
                expected
            );
            if expected != 0 {
                for (function, kind) in [
                    ("countAscii", "ascii_scan"),
                    ("copyAscii", "ascii_scan"),
                    ("decodeUnits", "byte_string"),
                ] {
                    let f = &report.functions[function_id(function) as usize];
                    assert!(
                        f.selected && f.native_regions.iter().any(|r| r.kind == kind && r.pc == 0),
                        "{function} missed {kind}: {:?}",
                        f.reason
                    );
                }
                for name in ["overlaps", "outside"] {
                    let predicate = &report.functions[function_id(name) as usize];
                    assert_eq!(
                        predicate.native_regions.iter().any(|r| r.kind == "record_predicate" && r.pc == 0),
                        std::env::var_os("IBEX_AOT_NO_ARM_RECORD_CMP").is_none(),
                        "{name}"
                    );
                }
                let sites: Vec<_> = report
                    .functions
                    .iter()
                    .flat_map(|f| &f.inlined_calls)
                    .collect();
                assert_eq!(sites.len(), 1 + usize::from(profiled));
                let edges = &report.functions[caller as usize].inlined_calls;
                assert_eq!(edges.len(), usize::from(profiled));
                if profiled {
                    assert_eq!((edges[0].pc, edges[0].callee_fn_id), (site, target));
                }
                let other = sites.iter().find(|s| s.callee_fn_id != target).unwrap();
                let callee = view.function_meta(other.callee_fn_id).unwrap();
                assert_eq!(
                    view.string_to_rust(callee.name_str).as_deref(),
                    Some("closer")
                );
            }
            let path = dir.join(name);
            let object = path.with_extension("o");
            fs::write(&object, obj).unwrap();
            assert!(
                Command::new("clang")
                    .arg(object)
                    .arg(&rt)
                    .args(["-Wl,-dead_strip", "-o"])
                    .arg(&path)
                    .status()
                    .unwrap()
                    .success()
            );
            path
        };
        let reference = build("interpreted", r#"["absent"]"#, 0);
        let native = build(
            "mixed",
            r#"["apply2","multiply","plus","walkUntil","advance","gather","remainders","sameFields","fourViews","across","caller","eight","add","scale","update","forward","inspect","savedArray","flipPair","readQuad","savedSquare","squares","visit","closer","countAscii","copyAscii","decodeUnits","makePosition","readUnit","coldExit","overlaps","outside","membership","sameDoc"]"#,
            34,
        );
        let wrappers = [
            "walkUntil", "advance", "gather", "remainders", "sameFields", "fourViews",
            "across", "forward", "inspect", "savedArray", "sameDoc", "makePosition",
            "readUnit", "flipPair", "readQuad", "savedSquare", "squares", "visit",
            "countAscii", "copyAscii", "decodeUnits",
        ]
        .map(function_id);
        for stress in [false, true] {
            for budget in [
                None,
                Some("1"),
                Some("2"),
                Some("7"),
                Some("31"),
                Some("113"),
            ] {
                let run = |path: &std::path::Path| {
                    let mut cmd = Command::new(path);
                    cmd.args(["--print-fuel", "--no-lockdown"])
                        .env("IBEX_GC_STRESS", if stress { "1" } else { "0" });
                    if let Some(step) = budget {
                        cmd.args(["--step-fuel", step]);
                    }
                    let out = cmd.output().unwrap();
                    let log = String::from_utf8(out.stderr).unwrap();
                    assert!(out.status.success(), "{log}");
                    if path == native && budget.is_none() {
                        let stats: serde_json::Value = serde_json::from_str(
                            log.lines()
                                .find_map(|s| s.strip_prefix("IBEX_AOT_SUMMARY "))
                                .unwrap(),
                        )
                        .unwrap();
                        assert_eq!(stats["entered_functions"], 34, "{log}");
                        let rows: Vec<serde_json::Value> = log
                            .lines()
                            .filter_map(|s| s.strip_prefix("IBEX_AOT_CENSUS "))
                            .map(|s| serde_json::from_str(s).unwrap())
                            .collect();
                        let row = |id: u32| {
                            rows.iter()
                                .find(|r| r["fn_id"] == id)
                                .unwrap_or_else(|| panic!("fn#{id} {log}"))
                        };
                        // @ref LLP 0037.000#18 — all 18 numeric hits and three
                        // misses return through the same wrapper. Only the
                        // coercing multiply must enter the child when profiled.
                        for (id, count) in [(caller, 21), (function_id("plus"), 1)] {
                            let r = row(id);
                            assert_eq!(r["entries"], count, "{log}");
                            assert_eq!(r["completed"], count, "{log}");
                            assert_eq!(r["exits"], 0, "{log}");
                        }
                        // @ref LLP 0037.000#20 — both short-circuit paths and a live
                        // builtin should actually return inside the compiled function.
                        for name in ["overlaps", "outside"] {
                            assert!(row(function_id(name))["completed"].as_u64().unwrap() >= 28, "{log}");
                        }
                        if std::env::var("IBEX_AOT_SET_HAS").as_deref() == Ok("1") {
                            let member = row(function_id("membership"));
                            assert!(member["completed"].as_u64().unwrap() >= 20, "{log}");
                            assert_eq!(member["throws"], 1, "{log}");
                        }
                        let multiply = row(target);
                        let ordinary = if profiled { 0 } else { 18 };
                        assert_eq!(multiply["entries"], ordinary + 1, "{log}");
                        assert_eq!(multiply["completed"], ordinary, "{log}");
                        assert_eq!(multiply["resumed"], 1, "{log}");
                        assert_eq!(multiply["first_exit_pc"], 0, "{log}");
                        assert_eq!(multiply["first_exit_op"], "Mul", "{log}");
                        // @ref LLP 0037.000#13 — the first template is cold, then
                        // eleven pairs fit. Negative zero must take the VM path.
                        let pair = row(function_id("makePosition"));
                        assert_eq!(pair["entries"], 24);
                        assert_eq!(pair["completed"], if stress { 0 } else { 11 }, "{log}");
                        if !stress {
                            for id in wrappers {
                                let completed = row(id)["completed"].as_u64().unwrap();
                                assert!(completed > 0, "fn#{id} always exited\n{log}");
                            }
                        }
                        // A 300-column input takes multiple bounded chunks. Stress
                        // must leave every column pending for the interpreter.
                        let columns = stats["edit_row_columns"].as_u64().unwrap();
                        assert!(if stress { columns == 0 } else { columns >= 299 }, "{log}");
                        assert!(log.contains(r#""throws":15,"#), "{log}");
                    }
                    let fuel: Vec<_> = log
                        .lines()
                        .filter(|s| s.starts_with("fuel_spent=") || s.starts_with("pauses="))
                        .map(str::to_owned)
                        .collect();
                    assert_eq!(fuel.len(), 1 + usize::from(budget.is_some()));
                    (out.stdout, fuel)
                };
                assert_eq!(
                    run(&reference),
                    run(&native),
                    "step {budget:?}, stress {stress}"
                );
            }
        }
        fs::remove_dir_all(dir).unwrap();
    }

    // @ref LLP 0037.000#21 — a wrong prediction must leave the completed
    // call behind, including its heap effects, result and fuel charge.
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[test]
    #[ignore = "requires clang and IBEX_AOT_RT_LIB built with aot-census"]
    fn profiled_return_resumes_after_the_call() {
        use std::{fs, process::Command};
        use ibex_ssa::{compile_function_detailed, driver_obj::emit_standalone_object};
        if !ibex_ssa::BLOCK_PROFILES { return; }
        let bytes = script(r#"
            function pick(f, x, obj) {
                let y = f(x);
                if ((y & 1) !== 0) {
                    obj.count++;
                    y += obj.read(x);
                }
                return y;
            }
            function fold(n) {
                let sum = 0;
                for (let i=0; i<n; i++) {
                    if (i & 1) sum += i;
                    else sum -= i;
                }
                return sum;
            }
            let calls = 0, total = fold(32), throws = 0;
            function bump(x) { calls++; return x + 1; }
            const o = {count: 0, read(x){ if (x===6) throw 5; return x + this.count; }};
            for (let i=0; i<120; ++i) {
                try { total += pick(bump, i, o); }
                catch(e) { if(e!==5) throw e; ++throws; }
            }
            if (calls!==120 || o.count!==60 || throws!==1) throw "effects";
            console.log(total, calls, o.count, throws);
        "#);
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let rt = std::env::var_os("IBEX_AOT_RT_LIB").unwrap();
        let dir = std::env::temp_dir().join(format!("ibex-path-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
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
        let build = |count_blocks, aot_return_pc| {
            compile_function_detailed(&view, 1, &FeedbackSnapshot::default(), CompileConfig {
                target: TargetArch::Aarch64, count_blocks, verify_always: true,
                build: ibex_ssa::build::BuildConfig {
                    skip_profitability: true, aot_return_pc, ..Default::default()
                },
                ..Default::default()
            }).unwrap()
        };
        let (full, _, code) = build(true, None);
        assert_eq!(code.block_calls().len(), full.blocks.len());
        let pc = full.blocks.iter().find(|b| matches!(b.term, Terminator::Return(_))).unwrap().bc_pc;
        let (short, _, fast) = build(false, Some(pc));
        assert!(fast.block_calls().is_empty());
        assert_eq!(short.blocks.len(), 3);
        assert_eq!(short.blocks[1].bc_pc, pc);
        let cold = &short.blocks[2];
        let Terminator::Deopt { deopt } = cold.term else { panic!("missing continuation") };
        assert_eq!(short.deopts[deopt as usize].bc_pc, cold.bc_pc);
        let vm = link("vm", &[]);
        let measured = link("probes", &[code]);
        // Misclassify a live block as cold, then actually execute both
        // sides, including every backedge with single-tick grants.
        let (loop_hir, loop_lir, _) = compile_function_detailed(
            &view, 2, &FeedbackSnapshot::default(), CompileConfig {
                target: TargetArch::Aarch64,
                build: ibex_ssa::build::BuildConfig { skip_profitability: true, ..Default::default() },
                ..Default::default()
            },
        ).unwrap();
        let mut visits = vec![4096; loop_hir.blocks.len()];
        visits[1] = 0;
        let placed = ibex_ssa::arch::aarch64::emit_with_visits(
            &loop_hir, &loop_lir, false, &visits,
        ).unwrap();
        let ranges = placed.block_ranges();
        assert_eq!(ranges.len(), visits.len());
        assert!(ranges[1].start > ranges[2].start);
        let trial = link("trial", &[fast, placed]);
        for stress in ["0", "1"] {
            for grant in [None, Some("1"), Some("7"), Some("31")] {
                let run = |path: &std::path::Path| {
                    let mut cmd = Command::new(path);
                    cmd.args(["--print-fuel", "--no-lockdown"]).env("IBEX_GC_STRESS", stress);
                    if let Some(step) = grant { cmd.args(["--step-fuel", step]); }
                    let out = cmd.output().unwrap();
                    let log = String::from_utf8(out.stderr).unwrap();
                    assert!(out.status.success(), "{log}");
                    assert_eq!(log.contains("IBEX_AOT_BLOCK "), log.contains("IBEX_AOT_BLOCK_END "));
                    if path != measured { assert!(!log.contains("IBEX_AOT_BLOCK ")); }
                    if stress == "0" && grant.is_none() {
                        if path == trial {
                            assert!(log.lines().any(|l| l.starts_with("IBEX_AOT_EXIT ")
                                && l.contains(&format!(r#""fn_id":1,"pc":{},"#, cold.bc_pc))), "{log}");
                        } else if path == measured {
                            assert!(log.contains("IBEX_AOT_BLOCK_END "), "{log}");
                        }
                    }
                    let fuel: Vec<_> = log.lines().filter(|s| s.starts_with("fuel_spent=")
                        || s.starts_with("pauses=")).map(str::to_owned).collect();
                    assert_eq!(fuel.len(), 1 + usize::from(grant.is_some()));
                    (out.stdout, fuel)
                };
                let reference = run(&vm);
                assert_eq!(run(&measured), reference);
                assert_eq!(run(&trial), reference);
            }
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn explicit_selection_matches_object_symbols_and_reports_unmatched() {
        let bytes = script(PAIR);
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        for (name, other) in [("inc", "dec"), ("dec", "inc")] {
            let m = parse_selection_manifest(&format!(r#"["{name}", "absent"]"#)).unwrap();
            for fmt in [
                ObjFormat::MachOAarch64,
                ObjFormat::Elf64Aarch64,
                ObjFormat::Elf64X86_64,
            ] {
                let (obj, report) = compile(&view, fmt, Some(&m), None, None, None, |code, rows| {
                    emit_standalone_object_with_regions(
                        fmt,
                        &bytes,
                        view.header.num_functions as usize,
                        code,
                        rows,
                    )
                })
                .unwrap();
                assert_eq!(report.unmatched_selectors, ["absent"]);
                let json = serde_json::to_value(&report).unwrap();
                assert_eq!(json["backend"], "ssa");
                for row in json["functions"].as_array().unwrap() {
                    let selected = row["name"] == name;
                    assert_eq!(row["aotCompiled"], selected);
                    assert_eq!(row["textBytes"].as_u64().unwrap() > 0, selected);
                    let symbol = format!("ibex_ssa_fn_{}\0", row["fnId"]);
                    assert_eq!(
                        obj.windows(symbol.len()).any(|w| w == symbol.as_bytes()),
                        selected
                    );
                    if row["name"] == other {
                        assert_eq!(row["reason"], "not_selected");
                    }
                }
                assert_eq!(report.functions.iter().filter(|f| f.selected).count(), 1);
                assert_eq!(
                    report.total_text_bytes.unwrap(),
                    report.other_text_bytes.unwrap()
                        + report
                            .functions
                            .iter()
                            .filter_map(|f| f.text_bytes)
                            .sum::<u64>()
                );
            }
        }
    }

    #[test]
    fn text_cap_charges_shim_and_checks_final_object() {
        let bytes = script(PAIR);
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let m = parse_selection_manifest(r#"["inc","dec"]"#).unwrap();
        let with_cap = |cap, shim: usize, extra: usize| {
            compile(
                &view,
                ObjFormat::MachOAarch64,
                Some(&m),
                Some(cap),
                None,
                None,
                |code, _| {
                    let bodies = code
                        .iter()
                        .map(|c| c.bytes.len().next_multiple_of(16))
                        .sum::<usize>();
                    Ok((vec![], shim + bodies + if bodies == 0 { 0 } else { extra }))
                },
            )
        };
        assert!(with_cap(0, 1, 0).is_err());
        let (_, none) = with_cap(1, 1024, 0).unwrap();
        assert_eq!(none.total_text_bytes, Some(1024));
        assert_eq!(
            none.functions
                .iter()
                .filter(|f| f.reason.as_deref() == Some("text_budget"))
                .count(),
            2
        );
        assert!(with_cap(128, 0, 128 * 1024).is_err());
        let (_, all) = with_cap(128, 0, 0).unwrap();
        let first = all
            .functions
            .iter()
            .find(|f| f.selected)
            .unwrap()
            .text_bytes
            .unwrap() as usize;
        let (_, one) = with_cap(128, 128 * 1024 - first.next_multiple_of(16), 0).unwrap();
        assert_eq!(one.functions.iter().filter(|f| f.selected).count(), 1);
        let json = serde_json::to_value(one).unwrap();
        assert_eq!(
            json["functions"]
                .as_array()
                .unwrap()
                .iter()
                .find(|f| f["selected"] == true)
                .unwrap()["name"],
            "inc"
        );
    }

    #[test]
    fn reports_decline_instead_of_silently_skipping() {
        let bytes = script("function answer() { return 42 } answer()");
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let (_, report) = compile(
            &view,
            ObjFormat::MachOAarch64,
            None,
            None,
            None,
            None,
            |code, rows| {
                emit_standalone_object_with_regions(
                    ObjFormat::MachOAarch64,
                    &bytes,
                    view.header.num_functions as usize,
                    code,
                    rows,
                )
            },
        )
        .unwrap();
        assert!(report.functions.iter().any(|f| {
            f.aot_compiled == Some(false)
                && f.reason
                    .as_deref()
                    .is_some_and(|r| r.contains("NotWorthCompiling"))
        }));
    }

    #[test]
    fn c11_report_obeys_mask_and_labels_analysis_only() {
        let bytes = script(PAIR);
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        for name in ["inc", "dec"] {
            let m = parse_selection_manifest(&format!(r#"["{name}"]"#)).unwrap();
            let (weights, _) = selection_weights(&view, Some(&m)).unwrap();
            let opts = ibex_aot::EmitOptions {
                compile_mask: Some(weights.iter().map(|w| *w > 0).collect()),
                ..Default::default()
            };
            let c = ibex_aot::emit_c_module_with_options(&bytes, &opts).unwrap();
            let report = Report::c11(&view, &opts, None, "native").unwrap();
            let json = serde_json::to_value(report).unwrap();
            for row in json["functions"].as_array().unwrap() {
                let selected = row["name"] == name;
                assert_eq!(row["aotCompiled"], selected);
                assert_eq!(row["eligible"], true);
                assert_eq!(
                    c.contains(&format!("    ibex_aot_fn_{},", row["fnId"])),
                    selected
                );
            }
        }
        let analysis = Report::c11(&view, &Default::default(), None, "analysis").unwrap();
        assert!(analysis.functions.iter().all(|f| f.aot_compiled.is_none()));
    }
}
