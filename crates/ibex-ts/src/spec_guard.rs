//! Contract ratchet (`--spec-lock`) and specification-strength analyzer (`--spec-strength`) (v0.5.3).
//!
//! Directly defeats AI-agent spec gaming / Goodharting:
//! 1. **Theorem vs. Proof-Hint split (`TheoremLock`):** hashes the promised contract surface
//!    (`requires`, `ensures`, signature, param modes, `@ibx:require`, tier) independently from
//!    proof hints (`invariant`, `assert`, `decreases`), emitting `IBX4001 [THEOREM_WEAKENED]`
//!    on unauthorized weakening while allowing free proof-hint edits.
//! 2. **Zero-recompile output perturbation:** evaluates `ensures(...)` against perturbed outputs
//!    (`result := 0`, `result ± 1`, `-result`, `Out[i] ± 1`, swap `Out[0] <-> Out[1]`) in milliseconds.
//! 3. **Fast batched IR mutation testing:** mutates comparisons (`>` ↔ `>=`, `<` ↔ `<=`), increments,
//!    and `Out` writes directly on `TypedIR`, reporting exact `killed / total` spec strength.
//! 4. **Degenerate-path detector:** warns when >95% of valid inputs return a single constant sentinel.

use std::fmt::Write as _;

use crate::CheckedModule;
use crate::diag::{Diagnostic, Severity, push_json_str};
use crate::ir::*;
use crate::trap::sha256_hex;
use crate::types::{FnId, ParamMode, Ty};

/// Span-free, canonical theorem surface for one function (used by `--spec-lock`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FnTheoremSurface {
    pub fn_name: String,
    pub file: String,
    pub line: u32,
    pub col: u32,
    pub exported: bool,
    pub signature: String,
    pub tier: String,
    pub facets: Vec<String>,
    pub requires: Vec<String>,
    pub ensures: Vec<String>,
    pub theorem_hash: String,
    pub proof_hint_hash: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModuleTheoremLock {
    pub file: String,
    pub functions: Vec<FnTheoremSurface>,
}

#[derive(Clone, Debug)]
pub struct LockViolation {
    pub fn_name: String,
    pub kind: &'static str,
    pub detail: String,
}

#[derive(Clone, Debug)]
pub struct LockCheckReport {
    pub ok: bool,
    pub violations: Vec<LockViolation>,
    pub diagnostics: Vec<Diagnostic>,
}

/// Snapshot the canonical pre-monomorph theorem surface of a HOF or generic template function
/// (`LLP 0020.009 M1.3/M2.1`) before monomorphization erases the polymorphic template.
pub(crate) fn snapshot_template_spec(
    f: &Function,
    module: &Module,
    diags: &crate::diag::DiagBag,
) -> crate::ir::TemplateSpecSurface {
    let (line, col) = diags.line_col(f.span);
    let mut sig = String::new();
    for (pi, &pid) in f.params.iter().enumerate() {
        if pi > 0 {
            sig.push(',');
        }
        let l = &f.locals[pid.0 as usize];
        let mode = match l.param_mode {
            ParamMode::In => "In",
            ParamMode::Out => "Out",
            ParamMode::InOut => "InOut",
        };
        let _ = write!(sig, "{mode}:{}", ty_lock_sig(l.ty, module));
        if let Some((lo, hi)) = l.range {
            let _ = write!(sig, "[{lo}..{hi}]");
        }
        if let Some(b) = l.brand {
            let _ = write!(sig, "@{}", module.interner.resolve(b));
        }
    }
    let _ = write!(sig, "->{}", ty_lock_sig(f.ret_ty, module));
    if let Some((lo, hi)) = f.ret_range {
        let _ = write!(sig, "[{lo}..{hi}]");
    }
    if let Some(b) = f.ret_brand {
        let _ = write!(sig, "@{}", module.interner.resolve(b));
    }
    crate::emit_view_bundle::append_bundle_lock_sig(f, &mut sig);
    let facets = req_facets_list(f.req);
    let mut requires = Vec::new();
    let mut ensures = Vec::new();
    for s in &f.body {
        match s {
            Stmt::Contract {
                kind: ContractKind::Requires,
                cond,
                ..
            } => requires.push(canonical_expr(cond, f, module)),
            Stmt::Contract {
                kind: ContractKind::Ensures,
                cond,
                ..
            } => ensures.push(canonical_expr(cond, f, module)),
            _ => break,
        }
    }
    let mut hints = Vec::new();
    collect_proof_hints(&f.body, f, module, &mut hints);
    crate::ir::TemplateSpecSurface {
        name: f.name.clone(),
        sym: f.sym,
        exported: f.exported,
        signature: sig,
        facets,
        requires,
        ensures,
        hints,
        file: module.filename.clone(),
        line,
        col,
    }
}

impl ModuleTheoremLock {
    /// Extract the span-free theorem lock directly from a certified module.
    pub fn from_checked(checked: &CheckedModule) -> Self {
        let mut unmangled_counts: rustc_hash::FxHashMap<&str, usize> = Default::default();
        for f in &checked.module.functions {
            if !f.is_monomorph_clone && !f.is_synthetic_cb {
                *unmangled_counts.entry(crate::module_scope::strip_ibxm_prefix(&f.name)).or_insert(0) += 1;
            }
        }
        for tmpl in &checked.module.template_specs {
            *unmangled_counts.entry(crate::module_scope::strip_ibxm_prefix(&tmpl.name)).or_insert(0) += 1;
        }
        let mut functions = Vec::with_capacity(
            checked.module.functions.len() + checked.module.template_specs.len(),
        );
        for (i, f) in checked.module.functions.iter().enumerate() {
            if f.is_monomorph_clone || f.is_synthetic_cb {
                continue;
            }
            let entry = checked.report.functions.get(i);
            let tier = entry.map_or("T1", |e| e.tier).to_owned();
            let fn_file = entry.map_or_else(|| checked.module.filename.clone(), |e| e.file.clone());
            let line = entry.map_or(1, |e| e.line);
            let col = entry.map_or(1, |e| e.col);
            let mut sig = String::new();
            for (pi, &pid) in f.params.iter().enumerate() {
                if pi > 0 {
                    sig.push(',');
                }
                let l = &f.locals[pid.0 as usize];
                let mode = match l.param_mode {
                    ParamMode::In => "In",
                    ParamMode::Out => "Out",
                    ParamMode::InOut => "InOut",
                };
                let _ = write!(sig, "{mode}:{}", ty_lock_sig(l.ty, &checked.module));
                if let Some((lo, hi)) = l.range {
                    let _ = write!(sig, "[{lo}..{hi}]");
                }
                if let Some(b) = l.brand {
                    let _ = write!(sig, "@{}", checked.module.interner.resolve(b));
                }
            }
            let _ = write!(sig, "->{}", ty_lock_sig(f.ret_ty, &checked.module));
            if let Some((lo, hi)) = f.ret_range {
                let _ = write!(sig, "[{lo}..{hi}]");
            }
            if let Some(b) = f.ret_brand {
                let _ = write!(sig, "@{}", checked.module.interner.resolve(b));
            }
            crate::emit_view_bundle::append_bundle_lock_sig(f, &mut sig);

            let facets = req_facets_list(f.req);
            let mut requires = Vec::new();
            let mut ensures = Vec::new();
            for s in &f.body {
                match s {
                    Stmt::Contract {
                        kind: ContractKind::Requires,
                        cond,
                        ..
                    } => requires.push(canonical_expr(cond, f, &checked.module)),
                    Stmt::Contract {
                        kind: ContractKind::Ensures,
                        cond,
                        ..
                    } => ensures.push(canonical_expr(cond, f, &checked.module)),
                    _ => break,
                }
            }
            let mut hints = Vec::new();
            collect_proof_hints(&f.body, f, &checked.module, &mut hints);

            let lock_name = crate::module_scope::lock_fn_name(&f.name, &unmangled_counts);
            let th_raw = format!(
                "{}|{}|{}|{}|{}|{}|{}",
                lock_name,
                f.exported,
                sig,
                tier,
                facets.join(","),
                requires.join(";"),
                ensures.join(";")
            );
            let hint_raw = hints.join(";");
            functions.push(FnTheoremSurface {
                fn_name: lock_name,
                file: fn_file,
                line,
                col,
                exported: f.exported,
                signature: sig,
                tier,
                facets,
                requires,
                ensures,
                theorem_hash: sha256_hex(th_raw.as_bytes()),
                proof_hint_hash: sha256_hex(hint_raw.as_bytes()),
            });
        }
        // Lock canonical pre-monomorph HOF & generic templates with worst-tier aggregation (`LLP 0020.009 M1.3`).
        let rank = |t: &str| match t {
            "T0" => 0u8,
            "T1" => 1u8,
            "T2" => 2u8,
            _ => 3u8,
        };
        for tmpl in &checked.module.template_specs {
            let mut worst_tier: Option<&str> = None;
            for (i, f) in checked.module.functions.iter().enumerate() {
                if f.source_template_sym == Some(tmpl.sym) {
                    let t = checked
                        .report
                        .functions
                        .get(i)
                        .map_or("T1", |e| e.tier);
                    worst_tier = Some(match worst_tier {
                        Some(cur) if rank(t) <= rank(cur) => cur,
                        _ => t,
                    });
                }
            }
            let tier = worst_tier.unwrap_or("UNINSTANTIATED").to_owned();
            let lock_name = crate::module_scope::lock_fn_name(&tmpl.name, &unmangled_counts);
            let th_raw = format!(
                "{}|{}|{}|{}|{}|{}|{}",
                lock_name,
                tmpl.exported,
                tmpl.signature,
                tier,
                tmpl.facets.join(","),
                tmpl.requires.join(";"),
                tmpl.ensures.join(";")
            );
            let hint_raw = tmpl.hints.join(";");
            functions.push(FnTheoremSurface {
                fn_name: lock_name,
                file: tmpl.file.clone(),
                line: tmpl.line,
                col: tmpl.col,
                exported: tmpl.exported,
                signature: tmpl.signature.clone(),
                tier,
                facets: tmpl.facets.clone(),
                requires: tmpl.requires.clone(),
                ensures: tmpl.ensures.clone(),
                theorem_hash: sha256_hex(th_raw.as_bytes()),
                proof_hint_hash: sha256_hex(hint_raw.as_bytes()),
            });
        }
        Self {
            file: checked.module.filename.clone(),
            functions,
        }
    }

    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"specLockVersion\":1,\"file\":");
        push_json_str(&mut out, &self.file);
        out.push_str(",\"functions\":[");
        for (i, f) in self.functions.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"name\":");
            push_json_str(&mut out, &f.fn_name);
            let _ = write!(out, ",\"exported\":{},\"sig\":", f.exported);
            push_json_str(&mut out, &f.signature);
            out.push_str(",\"tier\":");
            push_json_str(&mut out, &f.tier);
            out.push_str(",\"theoremHash\":");
            push_json_str(&mut out, &f.theorem_hash);
            out.push_str(",\"proofHintHash\":");
            push_json_str(&mut out, &f.proof_hint_hash);
            out.push_str(",\"facets\":[");
            for (j, x) in f.facets.iter().enumerate() {
                if j > 0 {
                    out.push(',');
                }
                push_json_str(&mut out, x);
            }
            out.push_str("],\"requires\":[");
            for (j, x) in f.requires.iter().enumerate() {
                if j > 0 {
                    out.push(',');
                }
                push_json_str(&mut out, x);
            }
            out.push_str("],\"ensures\":[");
            for (j, x) in f.ensures.iter().enumerate() {
                if j > 0 {
                    out.push(',');
                }
                push_json_str(&mut out, x);
            }
            out.push_str("]}");
        }
        out.push_str("]}");
        out
    }
}

/// Compare `current` against a locked `baseline` theorem surface.
/// Pure implementation or proof-hint (`invariant`/`assert`/`decreases`) changes NEVER fail;
/// adding/strengthening `requires`, dropping/modifying `ensures`, dropping facets, or regressing
/// `T0 -> T1` emits `IBX4001 [THEOREM_WEAKENED]`.
pub fn check_theorem_lock(
    baseline: &ModuleTheoremLock,
    current: &ModuleTheoremLock,
) -> LockCheckReport {
    let mut violations = Vec::new();
    let mut diagnostics = Vec::new();

    let tier_rank = |t: &str| match t {
        "T0" => 0u8,
        "T1" => 1u8,
        "T2" => 2u8,
        _ => 3u8,
    };

    for bf in &baseline.functions {
        let Some(cf) = current.functions.iter().find(|f| f.fn_name == bf.fn_name) else {
            if bf.exported {
                push_lock_viol(
                    &bf.file,
                    (bf.line, bf.col),
                    &bf.fn_name,
                    "export-removed",
                    format!("Exported function `{}` was removed from `{}`", bf.fn_name, current.file),
                    &mut violations,
                    &mut diagnostics,
                );
            }
            continue;
        };
        if bf.exported && !cf.exported {
            push_lock_viol(
                &cf.file,
                (cf.line, cf.col),
                &bf.fn_name,
                "export-removed",
                format!("Exported function `{}` dropped `export` modifier", bf.fn_name),
                &mut violations,
                &mut diagnostics,
            );
        }
        if bf.signature != cf.signature {
            push_lock_viol(
                &cf.file,
                (cf.line, cf.col),
                &bf.fn_name,
                "signature-changed",
                format!(
                    "Function `{}` signature/modes changed: `{}` -> `{}`",
                    bf.fn_name, bf.signature, cf.signature
                ),
                &mut violations,
                &mut diagnostics,
            );
        }
        if bf.tier != "UNINSTANTIATED" && cf.tier == "UNINSTANTIATED" {
            push_lock_viol(
                &cf.file,
                (cf.line, cf.col),
                &bf.fn_name,
                "template-uninstantiated",
                format!(
                    "Locked template `{}` lost all live call sites (was `{}`)",
                    bf.fn_name, bf.tier
                ),
                &mut violations,
                &mut diagnostics,
            );
        } else if tier_rank(&cf.tier) > tier_rank(&bf.tier) {
            push_lock_viol(
                &cf.file,
                (cf.line, cf.col),
                &bf.fn_name,
                "tier-regression",
                format!("Function `{}` regressed from `{}` to `{}`", bf.fn_name, bf.tier, cf.tier),
                &mut violations,
                &mut diagnostics,
            );
        }
        for fac in &bf.facets {
            if !cf.facets.contains(fac) {
                push_lock_viol(
                    &cf.file,
                    (cf.line, cf.col),
                    &bf.fn_name,
                    "facet-dropped",
                    format!("Function `{}` dropped `@ibx:require({fac})`", bf.fn_name),
                    &mut violations,
                    &mut diagnostics,
                );
            }
        }
        // Any NEW `requires` clause not in baseline potentially strengthens the precondition!
        for req in &cf.requires {
            if !bf.requires.contains(req) {
                push_lock_viol(
                    &cf.file,
                    (cf.line, cf.col),
                    &bf.fn_name,
                    "requires-strengthened",
                    format!(
                        "Function `{}` added/modified `requires` precondition `{req}` (may narrow accepted inputs and weaken the locked contract)",
                        bf.fn_name
                    ),
                    &mut violations,
                    &mut diagnostics,
                );
            }
        }
        // Any BASELINE `ensures` clause missing from current potentially weakens the postcondition!
        for ens in &bf.ensures {
            if !cf.ensures.contains(ens) {
                push_lock_viol(
                    &cf.file,
                    (cf.line, cf.col),
                    &bf.fn_name,
                    "ensures-weakened",
                    format!(
                        "Function `{}` removed/modified `ensures` postcondition `{ens}`",
                        bf.fn_name
                    ),
                    &mut violations,
                    &mut diagnostics,
                );
            }
        }
    }

    LockCheckReport {
        ok: violations.is_empty(),
        violations,
        diagnostics,
    }
}

fn push_lock_viol(
    file: &str,
    (line, col): (u32, u32),
    fn_name: &str,
    kind: &'static str,
    detail: String,
    violations: &mut Vec<LockViolation>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    diagnostics.push(Diagnostic {
        code: "IBX4001",
        severity: Severity::Error,
        file: file.to_owned(),
        line,
        col,
        message: format!("[THEOREM_WEAKENED] ({kind}) {detail}"),
        why: "The locked contract surface cannot be weakened silently during implementation repair.".to_owned(),
        fix_hint: "Repair the implementation or proof hints (`invariant`/`assert`) without altering `requires`/`ensures`, or regenerate the lock baseline if the contract change is intentional.".to_owned(),
        edits: Vec::new(),
        contract_edits: Vec::new(),
        origin: None,
    });
    violations.push(LockViolation {
        fn_name: fn_name.to_owned(),
        kind,
        detail,
    });
}

fn req_facets_list(r: CertReq) -> Vec<String> {
    let mut v = Vec::new();
    for (flag, name) in [
        (r.no_alloc, "no-alloc"),
        (r.bounds_eliminated, "bounds-eliminated"),
        (r.no_indirect_call, "no-indirect-call"),
        (r.disjoint_buffers, "disjoint-buffers"),
        (r.no_vm_boundary, "no-vm-boundary"),
        (r.no_mutable_global, "no-mutable-global"),
        (r.total, "total"),
        (r.step_bounded, "step-bounded"),
        (r.pure, "pure"),
        (r.bit_exact, "bit-exact"),
        (r.trap_atomic, "trap-atomic"),
        (r.finite, "finite"),
        (r.no_trap, "no-trap"),
        (r.recursion_free, "recursion-free"),
        (r.max_stack_bytes.is_some(), "max-stack"),
        (r.no_io, "no-io"),
    ] {
        if flag {
            v.push(name.to_owned());
        }
    }
    v
}

/// Canonical span-free & rename-insensitive expression encoding for theorem hashing
/// (parameters normalized by positional index `p0`, `p1`, ...; exhaustive over all `ExprKind`s
/// and transitively hashes the bodies of helper functions called from contracts).
fn canonical_expr(e: &Expr, func: &Function, module: &Module) -> String {
    let mut visited = std::collections::BTreeSet::new();
    visited.insert(func.id);
    canonical_expr_rec(e, func, module, &mut visited)
}

fn canonical_fn_body_hash(
    callee: FnId,
    module: &Module,
    visited: &mut std::collections::BTreeSet<FnId>,
) -> String {
    if !visited.insert(callee) {
        return "rec".to_owned();
    }
    let f = &module.functions[callee.0 as usize];
    let mut raw = String::new();
    for s in &f.body {
        canonical_stmt_rec(s, f, module, visited, &mut raw);
        raw.push(';');
    }
    visited.remove(&callee);
    let h = sha256_hex(raw.as_bytes());
    h[..12].to_owned()
}

fn canonical_stmt_rec(
    s: &Stmt,
    func: &Function,
    module: &Module,
    visited: &mut std::collections::BTreeSet<FnId>,
    out: &mut String,
) {
    match s {
        Stmt::Let { local, init, .. } => {
            let _ = write!(
                out,
                "let l{}={}",
                local.0,
                canonical_expr_rec(init, func, module, visited)
            );
        }
        Stmt::Assign { local, value, .. } => {
            let _ = write!(
                out,
                "l{}={}",
                local.0,
                canonical_expr_rec(value, func, module, visited)
            );
        }
        Stmt::IndexAssign { buf, index, value, .. } => {
            let _ = write!(
                out,
                "{}[{}]={}",
                canonical_expr_rec(buf, func, module, visited),
                canonical_expr_rec(index, func, module, visited),
                canonical_expr_rec(value, func, module, visited)
            );
        }
        Stmt::BinaryWrite { kind, buf, offset, value, .. } => {
            let _ = write!(
                out,
                "w_{kind:?}({},{},{})",
                canonical_expr_rec(buf, func, module, visited),
                canonical_expr_rec(offset, func, module, visited),
                canonical_expr_rec(value, func, module, visited)
            );
        }
        Stmt::SimdStore { kind, buf, index, value, .. } => {
            let _ = write!(out, "simd_st_{kind:?}({},{},{})", canonical_expr_rec(buf, func, module, visited), canonical_expr_rec(index, func, module, visited), canonical_expr_rec(value, func, module, visited));
        }
        Stmt::Sha256CompressBlock { state, src, offset, .. } => {
            let _ = write!(out, "sha256_blk({},{},{})", canonical_expr_rec(state, func, module, visited), canonical_expr_rec(src, func, module, visited), canonical_expr_rec(offset, func, module, visited));
        }
        Stmt::If { cond, then_body, else_body, .. } => {
            let _ = write!(out, "if({}){{", canonical_expr_rec(cond, func, module, visited));
            for st in then_body {
                canonical_stmt_rec(st, func, module, visited, out);
                out.push(';');
            }
            out.push_str("}else{");
            for st in else_body {
                canonical_stmt_rec(st, func, module, visited, out);
                out.push(';');
            }
            out.push('}');
        }
        Stmt::While { cond, body, .. } => {
            let _ = write!(out, "while({}){{", canonical_expr_rec(cond, func, module, visited));
            for st in body {
                canonical_stmt_rec(st, func, module, visited, out);
                out.push(';');
            }
            out.push('}');
        }
        Stmt::ForCounted(cf) => {
            let _ = write!(
                out,
                "for(l{}={};{};{};{}){{",
                cf.iv.0,
                canonical_expr_rec(&cf.init, func, module, visited),
                canonical_expr_rec(&cf.limit, func, module, visited),
                cf.inclusive,
                cf.step
            );
            for st in &cf.body {
                canonical_stmt_rec(st, func, module, visited, out);
                out.push(';');
            }
            out.push('}');
        }
        Stmt::SwitchUnion { scrutinee, arms, default_body, .. } => {
            let _ = write!(out, "swu(l{}){{", scrutinee.0);
            for a in arms {
                let _ = write!(out, "c{}:", a.tag);
                for st in &a.body {
                    canonical_stmt_rec(st, func, module, visited, out);
                    out.push(';');
                }
            }
            out.push_str("d:");
            for st in default_body {
                canonical_stmt_rec(st, func, module, visited, out);
                out.push(';');
            }
            out.push('}');
        }
        Stmt::SwitchInt { scrutinee, arms, default_body, .. } => {
            let _ = write!(out, "swi({}){{", canonical_expr_rec(scrutinee, func, module, visited));
            for (tag, body) in arms {
                let _ = write!(out, "c{tag}:");
                for st in body {
                    canonical_stmt_rec(st, func, module, visited, out);
                    out.push(';');
                }
            }
            out.push_str("d:");
            for st in default_body {
                canonical_stmt_rec(st, func, module, visited, out);
                out.push(';');
            }
            out.push('}');
        }
        Stmt::Return { value, .. } => {
            out.push_str("ret");
            if let Some(v) = value {
                let _ = write!(out, "({})", canonical_expr_rec(v, func, module, visited));
            }
        }
        Stmt::Break { .. } => out.push_str("brk"),
        Stmt::Continue { .. } => out.push_str("cnt"),
        Stmt::ExprStmt { expr, .. } => out.push_str(&canonical_expr_rec(expr, func, module, visited)),
        Stmt::Print { args, .. } => {
            let a: Vec<String> = args
                .iter()
                .map(|x| canonical_expr_rec(x, func, module, visited))
                .collect();
            let _ = write!(out, "print({})", a.join(","));
        }
        Stmt::Fail { code, msg, .. } => {
            let _ = write!(
                out,
                "fail({},{msg:?})",
                canonical_expr_rec(code, func, module, visited)
            );
        }
        Stmt::Contract { kind, cond, .. } => {
            let _ = write!(
                out,
                "ctr_{kind:?}({})",
                canonical_expr_rec(cond, func, module, visited)
            );
        }
    }
}

fn canonical_expr_rec(
    e: &Expr,
    func: &Function,
    module: &Module,
    visited: &mut std::collections::BTreeSet<FnId>,
) -> String {
    match &e.kind {
        ExprKind::LitI32(v) => format!("i32({v})"),
        ExprKind::LitU32(v) => format!("u32({v})"),
        ExprKind::LitI53(v) => format!("i53({v})"),
        ExprKind::LitI64(v) => format!("i64({v})"),
        ExprKind::LitU64(v) => format!("u64({v})"),
        ExprKind::LitF64(v) => format!("f64({:x})", v.to_bits()),
        ExprKind::LitBool(b) => format!("{b}"),
        ExprKind::BytesLit(b) => {
            let mut s = String::from("bytes(");
            for byte in b {
                let _ = write!(s, "{byte:02x}");
            }
            s.push(')');
            s
        }
        ExprKind::ConstTable(data) => format!("const_table({data:?})"),
        ExprKind::ComptimeTable { kind, len, .. } => format!("comptime_table({kind:?},{len})"),
        ExprKind::Local(l) => {
            if let Some(pi) = func.params.iter().position(|&p| p == *l) {
                format!("p{pi}")
            } else {
                format!("l{}", l.0)
            }
        }
        ExprKind::Global(g) => {
            let gd = &module.globals[g.0 as usize];
            let init_enc = canonical_expr_rec(&gd.init, func, module, visited);
            let h = sha256_hex(init_enc.as_bytes());
            let mut_tag = if gd.is_const { "const" } else { "let" };
            format!("g:{mut_tag}:{}#{}", gd.name, &h[..12])
        }
        ExprKind::FnRef(fid) | ExprKind::Closure { fn_id: fid, .. } => format!("fn:{}", module.functions[fid.0 as usize].name),
        ExprKind::ResultVal => "result()".to_owned(),
        ExprKind::Wrap64Bin { op, left, right } => format!(
            "wrap64:{op:?}({}, {})",
            canonical_expr_rec(left, func, module, visited),
            canonical_expr_rec(right, func, module, visited)
        ),
        ExprKind::Bit64Un { op, arg } => format!(
            "bit64:{op:?}({})",
            canonical_expr_rec(arg, func, module, visited)
        ),
        ExprKind::FloatBits { op, args } => {
            let parts: Vec<String> = args
                .iter()
                .map(|a| canonical_expr_rec(a, func, module, visited))
                .collect();
            format!("fbits:{op:?}({})", parts.join(", "))
        }
        ExprKind::Old(inner) => format!("old({})", canonical_expr_rec(inner, func, module, visited)),
        ExprKind::RangedCheck {
            expr,
            lo,
            hi,
            runtime_checked,
            ..
        } => {
            let tag = if *runtime_checked {
                "checked_ranged"
            } else {
                "ranged"
            };
            format!("{tag}<{lo},{hi}>({})", canonical_expr_rec(expr, func, module, visited))
        }
        ExprKind::Clamp { val, lo, hi, .. } => format!(
            "clamp({}, {}, {})",
            canonical_expr_rec(val, func, module, visited),
            canonical_expr_rec(lo, func, module, visited),
            canonical_expr_rec(hi, func, module, visited)
        ),
        ExprKind::ValueArrayPush { arr, value } => format!(
            "{}.push({})",
            canonical_expr_rec(arr, func, module, visited),
            canonical_expr_rec(value, func, module, visited)
        ),
        ExprKind::ValueArrayPop { arr } => {
            format!("{}.pop()", canonical_expr_rec(arr, func, module, visited))
        }
        ExprKind::ValueArrayClear { arr } => {
            format!("{}.clear()", canonical_expr_rec(arr, func, module, visited))
        }
        ExprKind::LengthGet { buf } => {
            format!("{}.length", canonical_expr_rec(buf, func, module, visited))
        }
        ExprKind::Un { op, arg } => {
            format!("({op:?} {})", canonical_expr_rec(arg, func, module, visited))
        }
        ExprKind::Cast { to, arg, mode } => format!(
            "cast<{}:{mode:?}>({})",
            ty_lock_sig(*to, module),
            canonical_expr_rec(arg, func, module, visited)
        ),
        ExprKind::Bin { op, left, right } => format!(
            "({} {op:?} {})",
            canonical_expr_rec(left, func, module, visited),
            canonical_expr_rec(right, func, module, visited)
        ),
        ExprKind::I53Bin { op, left, right, .. } => format!(
            "({} i53:{op:?} {})",
            canonical_expr_rec(left, func, module, visited),
            canonical_expr_rec(right, func, module, visited)
        ),
        ExprKind::IntDiv { op, left, right, .. } => format!(
            "({} {op:?} {})",
            canonical_expr_rec(left, func, module, visited),
            canonical_expr_rec(right, func, module, visited)
        ),
        ExprKind::IndexGet { buf, index, .. } => format!(
            "{}[{}]",
            canonical_expr_rec(buf, func, module, visited),
            canonical_expr_rec(index, func, module, visited)
        ),
        ExprKind::SlabAtField {
            slab,
            struct_id,
            index,
            field_idx,
            ..
        } => {
            let fname = &module.types.struct_def(*struct_id).fields[*field_idx].name;
            format!(
                "slab({}[{}].{fname})",
                canonical_expr_rec(slab, func, module, visited),
                canonical_expr_rec(index, func, module, visited)
            )
        }
        ExprKind::SlabRowRev { slab, index, .. } => format!(
            "slab_rev({},{})",
            canonical_expr_rec(slab, func, module, visited),
            canonical_expr_rec(index, func, module, visited)
        ),
        ExprKind::BinaryRead { kind, buf, offset, .. } => format!(
            "read_{kind:?}({},{})",
            canonical_expr_rec(buf, func, module, visited),
            canonical_expr_rec(offset, func, module, visited)
        ),
        ExprKind::BufFormatWrite {
            kind,
            buf,
            offset,
            value,
            ..
        } => format!(
            "fmt_write_{kind:?}({},{},{})",
            canonical_expr_rec(buf, func, module, visited),
            canonical_expr_rec(offset, func, module, visited),
            canonical_expr_rec(value, func, module, visited)
        ),
        ExprKind::ParseF64 { buf, start, end, .. } => format!(
            "parseF64({},{},{})",
            canonical_expr_rec(buf, func, module, visited),
            canonical_expr_rec(start, func, module, visited),
            canonical_expr_rec(end, func, module, visited)
        ),
        ExprKind::SimdLoad { kind, buf, index, .. } => format!(
            "simd_ld_{kind:?}({},{})",
            canonical_expr_rec(buf, func, module, visited),
            canonical_expr_rec(index, func, module, visited)
        ),
        ExprKind::SimdOp { op, args } => {
            let ps: Vec<String> = args
                .iter()
                .map(|a| canonical_expr_rec(a, func, module, visited))
                .collect();
            format!("simd_{op:?}({})", ps.join(","))
        }
        ExprKind::OpenSlab { bytes, struct_id } => format!(
            "openSlab<{}>({})",
            ty_lock_sig(Ty::Struct(*struct_id), module),
            canonical_expr_rec(bytes, func, module, visited)
        ),
        ExprKind::NewTypedArray { kind, len, .. } => format!(
            "new_{kind:?}({})",
            canonical_expr_rec(len, func, module, visited)
        ),
        ExprKind::FixedArrayLit { elems, .. } => {
            let ps: Vec<String> = elems
                .iter()
                .map(|a| canonical_expr_rec(a, func, module, visited))
                .collect();
            format!("fixedArrayOf({})", ps.join(","))
        }
        ExprKind::FixedArrayRepeat { fill, .. } => {
            format!("fixedArray({})", canonical_expr_rec(fill, func, module, visited))
        }
        ExprKind::FixedArrayInit { body, .. } => {
            format!("fixedArrayInit({})", canonical_expr_rec(body, func, module, visited))
        }
        ExprKind::FixedArrayWith {
            base, index, value, ..
        } => format!(
            "fixedArrayWith({},{},{})",
            canonical_expr_rec(base, func, module, visited),
            canonical_expr_rec(index, func, module, visited),
            canonical_expr_rec(value, func, module, visited)
        ),
        ExprKind::NewValueArray { elem, initial_cap } => format!(
            "new_va<{}>({})",
            ty_lock_sig(elem.ty(), module),
            canonical_expr_rec(initial_cap, func, module, visited)
        ),
        ExprKind::StrSlice { base, start, end, .. } => format!(
            "strSlice({},{},{})",
            canonical_expr_rec(base, func, module, visited),
            canonical_expr_rec(start, func, module, visited),
            canonical_expr_rec(end, func, module, visited)
        ),
        ExprKind::Subarray { base, start, end, .. } => format!(
            "subarray({},{},{})",
            canonical_expr_rec(base, func, module, visited),
            canonical_expr_rec(start, func, module, visited),
            canonical_expr_rec(end, func, module, visited)
        ),
        ExprKind::StrOp { op, args } => {
            let a: Vec<String> = args
                .iter()
                .map(|x| canonical_expr_rec(x, func, module, visited))
                .collect();
            format!("str_{op:?}({})", a.join(","))
        }
        ExprKind::FieldGet { base, field_idx, .. } => {
            format!("{}.f{field_idx}", canonical_expr_rec(base, func, module, visited))
        }
        ExprKind::Ternary {
            cond,
            then_expr,
            else_expr,
        } => format!(
            "({}?{}:{})",
            canonical_expr_rec(cond, func, module, visited),
            canonical_expr_rec(then_expr, func, module, visited),
            canonical_expr_rec(else_expr, func, module, visited)
        ),
        ExprKind::Quantifier {
            is_forall,
            lo,
            hi,
            body,
            ..
        } => format!(
            "{}({},{},{})",
            if *is_forall { "forall" } else { "exists" },
            canonical_expr_rec(lo, func, module, visited),
            canonical_expr_rec(hi, func, module, visited),
            canonical_expr_rec(body, func, module, visited)
        ),
        ExprKind::Call { callee, args } => {
            let a: Vec<String> = args
                .iter()
                .map(|x| canonical_expr_rec(x, func, module, visited))
                .collect();
            let bh = canonical_fn_body_hash(*callee, module, visited);
            format!("{}#{bh}({})", module.functions[callee.0 as usize].name, a.join(","))
        }
        ExprKind::CallParam { param, args } => {
            let a: Vec<String> = args
                .iter()
                .map(|x| canonical_expr_rec(x, func, module, visited))
                .collect();
            format!("fnparam(l{},[{}])", param.0, a.join(","))
        }
        ExprKind::Math { op, args } => {
            let a: Vec<String> = args
                .iter()
                .map(|x| canonical_expr_rec(x, func, module, visited))
                .collect();
            format!("Math.{op:?}({})", a.join(","))
        }
        ExprKind::UnionTag { base, .. } => {
            format!("{}.kind", canonical_expr_rec(base, func, module, visited))
        }
        ExprKind::UnionFieldGet {
            base,
            struct_id,
            field_idx,
            ..
        } => {
            let fname = &module.types.struct_def(*struct_id).fields[*field_idx].name;
            format!("{}.{fname}", canonical_expr_rec(base, func, module, visited))
        }
        ExprKind::StructLit {
            struct_id, fields, ..
        } => {
            let s = module.types.struct_def(*struct_id);
            let f: Vec<String> = fields
                .iter()
                .map(|x| canonical_expr_rec(x, func, module, visited))
                .collect();
            format!("{}{{{}}}", s.name, f.join(","))
        }
        ExprKind::UnionLit {
            union_id,
            arm_tag,
            fields,
            ..
        } => {
            let u = module.types.union_def(*union_id);
            let f: Vec<String> = fields
                .iter()
                .map(|x| canonical_expr_rec(x, func, module, visited))
                .collect();
            format!("{}#{arm_tag}{{{}}}", u.name, f.join(","))
        }
    }
}

fn ty_lock_sig(ty: Ty, module: &Module) -> String {
    match ty {
        Ty::Struct(sid) => {
            let s = module.types.struct_def(sid);
            let mut out = format!("{}{{", s.name);
            for (i, fld) in s.fields.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let _ = write!(out, "{}:{}", fld.name, ty_lock_sig(fld.ty, module));
                if let Some((lo, hi)) = fld.range {
                    let _ = write!(out, "[{lo}..{hi}]");
                }
                if let Some(b) = fld.brand {
                    let _ = write!(out, "@{}", module.interner.resolve(b));
                }
            }
            out.push('}');
            out
        }
        Ty::Union(uid) => {
            let u = module.types.union_def(uid);
            let mut out = format!("{}(", u.name);
            for (i, arm) in u.arms.iter().enumerate() {
                if i > 0 {
                    out.push('|');
                }
                out.push_str(&ty_lock_sig(Ty::Struct(arm.struct_id), module));
            }
            out.push(')');
            out
        }
        Ty::SlabView(sid) => format!("SlabView<{}>", ty_lock_sig(Ty::Struct(sid), module)),
        Ty::ValueArray(elem) => format!("ValueArray<{}>", ty_lock_sig(elem.ty(), module)),
        _ => ty.display(&module.types),
    }
}

fn collect_proof_hints(stmts: &[Stmt], func: &Function, module: &Module, out: &mut Vec<String>) {
    for s in stmts {
        match s {
            Stmt::Contract {
                kind: kind @ (ContractKind::Invariant | ContractKind::Decreases | ContractKind::Assert),
                cond,
                ..
            } => out.push(format!("{kind:?}:{}", canonical_expr(cond, func, module))),
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                collect_proof_hints(then_body, func, module, out);
                collect_proof_hints(else_body, func, module, out);
            }
            Stmt::While { body, .. } => collect_proof_hints(body, func, module, out),
            Stmt::ForCounted(cf) => collect_proof_hints(&cf.body, func, module, out),
            Stmt::SwitchUnion { arms, default_body, .. } => {
                for a in arms {
                    collect_proof_hints(&a.body, func, module, out);
                }
                collect_proof_hints(default_body, func, module, out);
            }
            Stmt::SwitchInt { arms, default_body, .. } => {
                for (_, b) in arms {
                    collect_proof_hints(b, func, module, out);
                }
                collect_proof_hints(default_body, func, module, out);
            }
            _ => {}
        }
    }
}


pub use crate::spec_guard_strength::{
    DegenerateWarning, MutantSurvivor, PerturbationSurvivor, SpecStrengthReport,
    analyze_spec_strength,
};
