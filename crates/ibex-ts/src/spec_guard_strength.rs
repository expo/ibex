//! Specification-strength analyzer: output perturbation, IR mutation, and degenerate-path detection
//! (split from `spec_guard.rs`).

use std::fmt::Write as _;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use crate::CheckedModule;
use crate::diag::push_json_str;
use crate::emit_js::{JsEmitOptions, emit_js};
use crate::ir::{ContractKind, ContractMode, Stmt};
use crate::spec_guard_mut::{
    SPEC_STRENGTH_DRIVER_JS, apply_mutant_site, collect_mutant_sites, perturb_returns,
};
use crate::types::{TaKind, Ty};

static SPEC_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

// === Part 2: Spec-Strength Analyzer (Output Perturbation + Code Mutation + Degenerate Paths) ===

#[derive(Clone, Debug)]
pub struct PerturbationSurvivor {
    pub file: String,
    pub fn_name: String,
    pub perturbation: String,
}

#[derive(Clone, Debug)]
pub struct MutantSurvivor {
    pub file: String,
    pub fn_name: String,
    pub line: u32,
    pub description: String,
}

#[derive(Clone, Debug)]
pub struct DegenerateWarning {
    pub file: String,
    pub fn_name: String,
    pub dominant_return: String,
    pub fraction_pct: u32,
}

#[derive(Clone, Debug)]
pub struct SpecStrengthReport {
    pub elapsed_ms: u64,
    pub perturbations_tested: usize,
    pub perturbations_killed: usize,
    pub perturbation_survivors: Vec<PerturbationSurvivor>,
    pub mutants_tested: usize,
    pub mutants_killed: usize,
    pub mutant_survivors: Vec<MutantSurvivor>,
    pub degenerate_warnings: Vec<DegenerateWarning>,
}

impl SpecStrengthReport {
    pub fn format_human(&self) -> String {
        let mut out = format!(
            "ibex-ts spec-strength ({} ms): perturbations {}/{} killed · code mutants {}/{} killed\n",
            self.elapsed_ms,
            self.perturbations_killed,
            self.perturbations_tested,
            self.mutants_killed,
            self.mutants_tested,
        );
        for p in &self.perturbation_survivors {
            let _ = writeln!(
                out,
                "  WEAK_SPEC `{}`: output perturbation `{}` still satisfied all `ensures(...)`",
                p.fn_name, p.perturbation
            );
        }
        for m in &self.mutant_survivors {
            let _ = writeln!(
                out,
                "  SURVIVED_MUTANT `{}` ({}:L{}): {} (not caught by any contract)",
                m.fn_name, m.file, m.line, m.description
            );
        }
        for d in &self.degenerate_warnings {
            let _ = writeln!(
                out,
                "  DEGENERATE_PATH `{}`: {}% of valid inputs returned `{}`",
                d.fn_name, d.fraction_pct, d.dominant_return
            );
        }
        out
    }

    pub fn format_json(&self) -> String {
        let mut out = format!(
            "{{\"elapsedMs\":{},\"perturbationsTested\":{},\"perturbationsKilled\":{},\"mutantsTested\":{},\"mutantsKilled\":{},\"perturbationSurvivors\":[",
            self.elapsed_ms,
            self.perturbations_tested,
            self.perturbations_killed,
            self.mutants_tested,
            self.mutants_killed
        );
        for (i, p) in self.perturbation_survivors.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"file\":");
            push_json_str(&mut out, &p.file);
            out.push_str(",\"fn\":");
            push_json_str(&mut out, &p.fn_name);
            out.push_str(",\"perturbation\":");
            push_json_str(&mut out, &p.perturbation);
            out.push('}');
        }
        out.push_str("],\"mutantSurvivors\":[");
        for (i, m) in self.mutant_survivors.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"file\":");
            push_json_str(&mut out, &m.file);
            out.push_str(",\"fn\":");
            push_json_str(&mut out, &m.fn_name);
            let _ = write!(out, ",\"line\":{},\"description\":", m.line);
            push_json_str(&mut out, &m.description);
            out.push('}');
        }
        out.push_str("],\"degenerateWarnings\":[");
        for (i, d) in self.degenerate_warnings.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"file\":");
            push_json_str(&mut out, &d.file);
            out.push_str(",\"fn\":");
            push_json_str(&mut out, &d.fn_name);
            let _ = write!(out, ",\"fractionPct\":{},\"dominantReturn\":", d.fraction_pct);
            push_json_str(&mut out, &d.dominant_return);
            out.push('}');
        }
        out.push_str("]}");
        out
    }
}

fn param_kind_spec(ty: Ty) -> Option<&'static str> {
    Some(match ty {
        Ty::Bool => "bool",
        Ty::I32 => "i32",
        Ty::U32 => "u32",
        Ty::I53 => "i53",
        Ty::F64 => "f64",
        Ty::TypedArray(TaKind::F64) => "Float64Array",
        Ty::TypedArray(TaKind::F32) => "Float32Array",
        Ty::TypedArray(TaKind::I32) => "Int32Array",
        Ty::TypedArray(TaKind::U32) => "Uint32Array",
        Ty::TypedArray(TaKind::I16) => "Int16Array",
        Ty::TypedArray(TaKind::U16) => "Uint16Array",
        Ty::TypedArray(TaKind::I8) => "Int8Array",
        Ty::TypedArray(TaKind::U8) | Ty::BytesView | Ty::StrSlice => "Uint8Array",
        _ => return None,
    })
}

/// Run zero-recompile output perturbation, degenerate-path detection, and fast batched
/// targeted code mutation over `checked` in a single sub-second Node execution!
pub fn analyze_spec_strength(checked: &CheckedModule) -> Result<SpecStrengthReport, String> {
    let t0 = Instant::now();
    let module = &checked.module;

    // Select eligible functions with supported scalar/buffer params.
    let mut targets = Vec::new();
    for (fi, f) in module.functions.iter().enumerate() {
        if matches!(f.name.as_str(), "main" | "benchMain") && !f.exported {
            continue;
        }
        if f.params
            .iter()
            .all(|&pid| param_kind_spec(f.locals[pid.0 as usize].ty).is_some())
        {
            targets.push(fi);
        }
    }
    if targets.is_empty() {
        return Ok(SpecStrengthReport {
            elapsed_ms: t0.elapsed().as_millis() as u64,
            perturbations_tested: 0,
            perturbations_killed: 0,
            perturbation_survivors: Vec::new(),
            mutants_tested: 0,
            mutants_killed: 0,
            mutant_survivors: Vec::new(),
            degenerate_warnings: Vec::new(),
        });
    }

    // Build output-perturbation variants AND targeted code mutants as isolated JS module closures!
    let base_js = emit_js(
        module,
        &JsEmitOptions {
            esm_exports: false,
            emit_runner: false,
            contracts: ContractMode::Check,
            force_checked_bounds: true,
        },
    );

    let mut script = String::with_capacity(base_js.len() * 2 + 8192);
    script.push_str("const __baseMod = (() => {\n");
    script.push_str(&base_js);
    script.push_str("\nreturn { ");
    for &fi in &targets {
        let f = &module.functions[fi];
        let js_sym = if f.exported && !f.bundle_params.is_empty() { format!("__ibx_core_{}", f.name) } else { f.name.clone() };
        let _ = write!(script, "{}: {js_sym}, ", f.name);
    }
    script.push_str("};\n})();\n");

    // 1. Output-perturbation variants for functions with `ensures(...)`:
    //    inject return-value perturbation RIGHT BEFORE `ensures` checks in a cloned IR!
    struct PertSpec {
        fn_name: String,
        label: String,
        var_name: String,
    }
    let mut pert_specs = Vec::new();
    for &fi in &targets {
        let f = &module.functions[fi];
        let has_ens = f
            .body
            .iter()
            .any(|s| matches!(s, Stmt::Contract { kind: ContractKind::Ensures, .. }));
        if !has_ens || !f.ret_ty.is_int() {
            continue;
        }
        for (tag, delta) in [("result := 0", 0i32), ("result + 1", 1), ("result - 1", -1)] {
            let mut m_clone = module.clone();
            perturb_returns(&mut m_clone.functions[fi].body, f.ret_ty, delta);
            let js_p = emit_js(
                &m_clone,
                &JsEmitOptions {
                    esm_exports: false,
                    emit_runner: false,
                    contracts: ContractMode::Check,
                    force_checked_bounds: true,
                },
            );
            let vname = format!("__pert_{}", pert_specs.len());
            let js_sym = if f.exported && !f.bundle_params.is_empty() { format!("__ibx_core_{}", f.name) } else { f.name.clone() };
            let _ = writeln!(script, "const {vname} = (() => {{\n{js_p}\nreturn {js_sym};\n}})();");
            pert_specs.push(PertSpec {
                fn_name: f.name.clone(),
                label: tag.to_owned(),
                var_name: vname,
            });
        }
    }

    // 2. Targeted code mutants (up to 16 per module: flip `<`/`<=`, `>`/`>=`, drop `Out` IndexAssign).
    struct MutSpec {
        fn_name: String,
        line: u32,
        desc: String,
        var_name: String,
    }
    let mut mut_specs = Vec::new();
    for &fi in &targets {
        let f = &module.functions[fi];
        let has_ens = f
            .body
            .iter()
            .any(|s| matches!(s, Stmt::Contract { kind: ContractKind::Ensures, .. }));
        if !has_ens {
            continue;
        }
        let sites = collect_mutant_sites(&f.body, 8);
        for (site_idx, (span, desc)) in sites.into_iter().enumerate() {
            let mut m_clone = module.clone();
            if apply_mutant_site(&mut m_clone.functions[fi].body, site_idx) {
                let js_m = emit_js(
                    &m_clone,
                    &JsEmitOptions {
                        esm_exports: false,
                        emit_runner: false,
                        contracts: ContractMode::Check,
                        force_checked_bounds: true,
                    },
                );
                let vname = format!("__mut_{}", mut_specs.len());
                let js_sym = if f.exported && !f.bundle_params.is_empty() { format!("__ibx_core_{}", f.name) } else { f.name.clone() };
                let _ = writeln!(script, "const {vname} = (() => {{\n{js_m}\nreturn {js_sym};\n}})();");
                let fn_entry = checked.report.functions.get(fi);
                let raw_line = span_to_line(&checked.source, span);
                let fn_raw_line = span_to_line(&checked.source, f.span);
                let line = fn_entry
                    .map_or(raw_line, |e| e.line + raw_line.saturating_sub(fn_raw_line));
                mut_specs.push(MutSpec {
                    fn_name: f.name.clone(),
                    line,
                    desc,
                    var_name: vname,
                });
            }
            if mut_specs.len() >= 16 {
                break;
            }
        }
    }

    script.push_str("const __targets = {\n");
    for &fi in &targets {
        let f = &module.functions[fi];
        let _ = write!(script, "  {:?}: {{ fn: __baseMod.{}, params: [", f.name, f.name);
        for (pi, &pid) in f.params.iter().enumerate() {
            if pi > 0 {
                script.push_str(", ");
            }
            let k = param_kind_spec(f.locals[pid.0 as usize].ty).unwrap_or("i32");
            let _ = write!(script, "{:?}", k);
        }
        script.push_str("] },\n");
    }
    script.push_str("};\n");

    script.push_str("const __perts = [\n");
    for p in &pert_specs {
        let _ = writeln!(
            script,
            "  {{ fnName: {:?}, label: {:?}, fn: {} }},",
            p.fn_name, p.label, p.var_name
        );
    }
    script.push_str("];\nconst __muts = [\n");
    for m in &mut_specs {
        let _ = writeln!(
            script,
            "  {{ fnName: {:?}, line: {}, desc: {:?}, fn: {} }},",
            m.fn_name, m.line, m.desc, m.var_name
        );
    }
    script.push_str("];\n");
    script.push_str(SPEC_STRENGTH_DRIVER_JS);

    let seq = SPEC_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = std::env::temp_dir().join(format!("ibx_spec_str_{}_{}.mjs", std::process::id(), seq));
    std::fs::write(&tmp_path, &script).map_err(|e| format!("write spec-strength harness: {e}"))?;
    let out = Command::new("node")
        .arg(&tmp_path)
        .output()
        .map_err(|e| format!("run spec-strength node: {e}"))?;
    let _ = std::fs::remove_file(&tmp_path);
    if !out.status.success() {
        return Err(format!("spec-strength harness failed: {}", String::from_utf8_lossy(&out.stderr)));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let (mut perturbation_survivors, mut mutant_survivors, mut degenerate_warnings) =
        (Vec::new(), Vec::new(), Vec::new());
    let (mut perturbations_killed, mut mutants_killed) = (0usize, 0usize);
    let file_for = |raw: &str| -> String {
        module.functions.iter().position(|f| f.name == raw)
            .and_then(|fi| checked.report.functions.get(fi))
            .map_or_else(|| checked.module.filename.clone(), |e| e.file.clone())
    };
    for line in stdout.lines() {
        if let Some(rest) = line.strip_prefix("PERT_KILLED ") {
            perturbations_killed = rest.trim().parse().unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("PERT_SURV ") {
            let mut p = rest.splitn(2, '\t');
            let raw = p.next().unwrap_or("");
            perturbation_survivors.push(PerturbationSurvivor {
                file: file_for(raw),
                fn_name: crate::module_scope::strip_ibxm_prefix(raw).to_owned(),
                perturbation: p.next().unwrap_or("").to_owned(),
            });
        } else if let Some(rest) = line.strip_prefix("MUT_KILLED ") {
            mutants_killed = rest.trim().parse().unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("MUT_SURV ") {
            let mut p = rest.splitn(3, '\t');
            let raw = p.next().unwrap_or("");
            mutant_survivors.push(MutantSurvivor {
                file: file_for(raw),
                fn_name: crate::module_scope::strip_ibxm_prefix(raw).to_owned(),
                line: p.next().unwrap_or("1").parse().unwrap_or(1),
                description: p.next().unwrap_or("").to_owned(),
            });
        } else if let Some(rest) = line.strip_prefix("DEGEN ") {
            let mut p = rest.splitn(3, '\t');
            let raw = p.next().unwrap_or("");
            degenerate_warnings.push(DegenerateWarning {
                file: file_for(raw),
                fn_name: crate::module_scope::strip_ibxm_prefix(raw).to_owned(),
                fraction_pct: p.next().unwrap_or("0").parse().unwrap_or(0),
                dominant_return: p.next().unwrap_or("").to_owned(),
            });
        }
    }
    Ok(SpecStrengthReport {
        elapsed_ms: t0.elapsed().as_millis() as u64,
        perturbations_tested: pert_specs.len(),
        perturbations_killed,
        perturbation_survivors,
        mutants_tested: mut_specs.len(),
        mutants_killed,
        mutant_survivors,
        degenerate_warnings,
    })
}

fn span_to_line(src: &str, span: u32) -> u32 {
    let end = (span as usize).min(src.len());
    (src.as_bytes()[..end].iter().filter(|&&b| b == b'\n').count() as u32) + 1
}
