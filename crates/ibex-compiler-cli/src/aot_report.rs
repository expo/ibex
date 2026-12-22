//! @ref LLP 0037.000#show-the-effect-of-one-decision — report actual selection and emission.
//! Build-time observations stop at emission. They cannot establish runtime coverage.

use ibex_aot::{AotTextReport, EmitOptions};
use ibex_bc::ModuleView;
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    backend: &'static str,
    phase: &'static str,
    ibc_sha256: String,
    pub unit: Option<String>,
    pub object_sha256: Option<String>,
    num_functions: u32,
    pub functions: Vec<Function>,
    pub budget_bytes: Option<u64>,
    pub total_text_bytes: Option<u64>,
    pub other_text_bytes: Option<u64>,
    pub unmatched_selectors: Vec<String>,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Function {
    pub fn_id: u32,
    name: String,
    file: Option<String>,
    line: Option<u32>,
    column: Option<u32>,
    code_len: u32,
    num_regs: u16,
    num_params: u16,
    pub eligible: Option<bool>,
    pub selected: bool,
    pub emitted: Option<bool>,
    pub aot_compiled: Option<bool>,
    pub reason: Option<String>,
    pub text_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub declined_ops: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub exit_pcs: Vec<u32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub native_regions: Vec<Loop>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub inlined_calls: Vec<InlinedCall>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<ProgramReport>,
    #[serde(flatten)]
    c11: Option<C11Tiers>,
}

/// Predictions before admission. A missing callee represents a dynamic call.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramReport {
    pub effects: Vec<&'static str>,
    pub guarded_effects: Vec<&'static str>,
    pub calls: Vec<PredictedCall>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refusal: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checkpoints: Option<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub private_calls: Vec<PrivateCall>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forwarded_fields: Option<usize>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrivateCall {
    pub pc: usize,
    pub callee: u32,
    pub numeric: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PredictedCall {
    pub pc: usize,
    pub callee: Option<u32>,
    pub source: &'static str,
    pub hits: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InlinedCall {
    pub pc: u32,
    pub callee_fn_id: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct C11Tiers {
    is_fast_leaf: bool,
    is_pure_numeric_leaf: bool,
    is_numeric_twin: bool,
    counted_loops: Vec<Loop>,
    missed_reasons: Vec<&'static str>,
}

#[derive(Serialize)]
pub struct Loop {
    pub pc: usize,
    pub kind: &'static str,
}

impl Report {
    pub fn new(
        view: &ModuleView<'_>,
        backend: &'static str,
        phase: &'static str,
    ) -> Result<Self, String> {
        let num_functions = view.header.num_functions;
        let mut functions = Vec::with_capacity(num_functions as usize);
        for fn_id in 0..num_functions {
            let meta = view
                .function_meta(fn_id)
                .ok_or_else(|| format!("missing meta for fn#{fn_id}"))?;
            let loc = view.lookup_line(fn_id, 0);
            functions.push(Function {
                fn_id,
                name: view
                    .string_to_rust(meta.name_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "<anonymous>".to_owned()),
                file: view.debug_func_source_file(fn_id),
                line: loc.map(|v| v.0),
                column: loc.map(|v| v.1),
                code_len: meta.code_len,
                num_regs: meta.num_regs,
                num_params: meta.num_params,
                ..Default::default()
            });
        }
        Ok(Self {
            backend,
            phase,
            ibc_sha256: super::sha256_hex_bytes(view.bytes),
            unit: None,
            object_sha256: None,
            num_functions,
            functions,
            budget_bytes: None,
            total_text_bytes: None,
            other_text_bytes: None,
            unmatched_selectors: Vec::new(),
        })
    }

    pub fn c11(
        view: &ModuleView<'_>,
        opts: &EmitOptions,
        text: Option<&AotTextReport>,
        phase: &'static str,
    ) -> Result<Self, String> {
        let mut report = Self::new(view, "c11", phase)?;
        if let Some(t) = text {
            report.budget_bytes = t.budget_bytes;
            report.total_text_bytes = Some(t.total_text_bytes);
            report.other_text_bytes = Some(t.other_text_bytes);
            report
                .unmatched_selectors
                .clone_from(&t.unmatched_selectors);
        }
        let plan = ibex_aot::report::analyze_module_report_with_options(view.bytes, opts)?;
        for (row, f) in report.functions.iter_mut().zip(plan.functions) {
            let measurement = text.map(|t| &t.entries[f.fn_id as usize]);
            row.eligible = Some(f.eligible);
            row.selected = f.aot_compiled;
            row.emitted = (phase != "analysis").then_some(row.selected);
            row.aot_compiled = (phase == "native").then_some(row.selected);
            row.text_bytes = measurement.map(|entry| entry.text_bytes);
            row.reason = if row.selected {
                None
            } else if measurement.is_some_and(|entry| entry.weight == 0) {
                Some("not_selected".into())
            } else if measurement.is_some_and(|entry| entry.screened_out) {
                Some("candidate_limit".into())
            } else if f.eligible && report.budget_bytes.is_some() {
                Some("text_budget".into())
            } else {
                f.missed_reasons.first().map(|s| s.to_string())
            };
            row.c11 = Some(C11Tiers {
                is_fast_leaf: f.is_fast_leaf,
                is_pure_numeric_leaf: f.is_pure_numeric_leaf,
                is_numeric_twin: f.is_numeric_twin,
                counted_loops: f
                    .counted_loops
                    .iter()
                    .map(|l| Loop {
                        pc: l.pc,
                        kind: l.kind,
                    })
                    .collect(),
                missed_reasons: f.missed_reasons,
            });
        }
        Ok(report)
    }

    pub fn print(&self, json: bool) {
        if json {
            println!(
                "{}",
                serde_json::to_string(self).expect("AOT report is valid JSON")
            );
            return;
        }
        println!(
            "AOT {} {} ({} functions)",
            self.backend, self.phase, self.num_functions
        );
        for f in &self.functions {
            let status = f.reason.as_deref().unwrap_or(if f.emitted == Some(true) {
                "emitted"
            } else {
                "planned"
            });
            print!("  fn#{:<4} {:<24} {status}", f.fn_id, f.name);
            if let Some(bytes) = f.text_bytes {
                print!(" text={bytes} B");
            }
            if let Some(tiers) = &f.c11 {
                if tiers.is_numeric_twin {
                    print!(" numeric_twin");
                }
                if tiers.is_pure_numeric_leaf {
                    print!(" pure_num_leaf");
                } else if tiers.is_fast_leaf {
                    print!(" fast_leaf");
                }
                for l in &tiers.counted_loops {
                    print!(" {}", l.kind);
                }
                if !tiers.missed_reasons.is_empty() {
                    print!(" missed={:?}", tiers.missed_reasons);
                }
            }
            if !f.declined_ops.is_empty() {
                print!(" declined={:?}", f.declined_ops);
            }
            if !f.exit_pcs.is_empty() {
                print!(" exit_pcs={:?}", f.exit_pcs);
            }
            for region in &f.native_regions {
                print!(" region={}@{}", region.kind, region.pc);
            }
            for call in &f.inlined_calls {
                print!(" inline=fn#{}@{}", call.callee_fn_id, call.pc);
            }
            println!();
        }
        if let Some(total) = self.total_text_bytes {
            print!("Total AOT .text: {total} bytes");
            if let Some(cap) = self.budget_bytes {
                print!(" [budget: {cap} bytes]");
            }
            println!();
        }
    }
}
