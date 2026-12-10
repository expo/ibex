//! Compiler-emitted, identifier-free Tier 2 structural summary for `ibex3c` (`ibex3-structural-v1`).
//! Emits ONLY counts, file-extension target histograms, admit-violation count, and closed-vocabulary
//! diagnostic codes — ZERO function/variable names and ZERO source code.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use ibex_compile::{AdmitPolicy, CompileOptions, compile_source};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ibex3SurfaceSummary {
    pub kind: String,
    pub module_count: usize,
    pub target_counts: BTreeMap<String, usize>,
    pub admit_violations: usize,
    pub audit_codes: Vec<String>,
}

pub fn compute_ibex_surface_summary(project_dir: &Path) -> Ibex3SurfaceSummary {
    let mut target_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut module_count = 0usize;
    let mut admit_violations = 0usize;
    let mut audit_codes: BTreeSet<String> = BTreeSet::new();

    if let Ok(rd) = fs::read_dir(project_dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let kind = if name.ends_with(".ibx.ts") {
                "ibx"
            } else if name.ends_with(".ts") || name.ends_with(".mts") {
                "ts"
            } else if name.ends_with(".js") || name.ends_with(".mjs") {
                "js"
            } else {
                continue;
            };
            module_count += 1;
            *target_counts.entry(kind.to_owned()).or_insert(0) += 1;

            if let Ok(src) = fs::read_to_string(&p) {
                let opts = CompileOptions {
                    is_typescript: kind != "js",
                    admit_policy: Some(AdmitPolicy::strict_app()),
                    ..Default::default()
                };
                if let Err(err) = compile_source(&src, &opts) {
                    admit_violations += 1;
                    let msg = format!("{err:?}");
                    if msg.contains("Admit") {
                        audit_codes.insert("IBX-ADMIT".to_owned());
                    } else if msg.contains("Parse") {
                        audit_codes.insert("IBX-PARSE".to_owned());
                    } else {
                        audit_codes.insert("IBX-COMPILE".to_owned());
                    }
                }
            }
        }
    }

    Ibex3SurfaceSummary {
        kind: "ibex3-structural-v1".to_owned(),
        module_count,
        target_counts,
        admit_violations,
        audit_codes: audit_codes.into_iter().collect(),
    }
}
