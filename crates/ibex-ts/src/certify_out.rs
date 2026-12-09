//! Write-only `Out<T>` parameter read/forward enforcement (`IBX1044`, split from `certify_scan.rs`).

use std::collections::{BTreeMap, BTreeSet};

use crate::certify_alias::{BufRoot, RootSet};
use crate::diag::{DiagBag, TextEdit};
use crate::ir::*;
use crate::types::Ty;

/// Enforce write-only `Out<T>` parameter semantics (`IBX1044`): reading from `Out<T>` buffer
/// elements or forwarding to any non-`Out<T>` callee parameter is rejected statically.
pub(crate) fn check_out_param_reads(
    module: &Module,
    func: &Function,
    roots: &BTreeMap<LocalId, RootSet>,
    diags: &mut DiagBag,
) {
    let mut out_params: BTreeSet<LocalId> = BTreeSet::new();
    for &pid in &func.params {
        let decl = &func.locals[pid.0 as usize];
        if decl.ty.is_buffer() && decl.param_mode == crate::types::ParamMode::Out {
            out_params.insert(pid);
        }
    }
    if out_params.is_empty() {
        return;
    }
    check_out_stmts(module, &func.body, &out_params, roots, diags, func);
}

fn expr_out_param_root(
    e: &Expr,
    out_params: &BTreeSet<LocalId>,
    roots: &BTreeMap<LocalId, RootSet>,
) -> Option<LocalId> {
    match &e.kind {
        ExprKind::Local(l) => {
            if out_params.contains(l) {
                return Some(*l);
            }
            if let Some(rs) = roots.get(l) {
                for r in &rs.roots {
                    if let BufRoot::Param(p) = r
                        && out_params.contains(p)
                    {
                        return Some(*p);
                    }
                }
            }
            None
        }
        ExprKind::Subarray { base, .. } | ExprKind::StrSlice { base, .. } => {
            expr_out_param_root(base, out_params, roots)
        }
        ExprKind::Ternary {
            then_expr,
            else_expr,
            ..
        } => expr_out_param_root(then_expr, out_params, roots)
            .or_else(|| expr_out_param_root(else_expr, out_params, roots)),
        _ => None,
    }
}

fn emit_out_read_error(diags: &mut DiagBag, func: &Function, p: LocalId, span: u32, detail: &str) {
    let decl = &func.locals[p.0 as usize];
    let pname = &decl.name;
    let contract_edits = build_out_to_inout_edits(diags.src(), decl);
    diags.error_with_contract_edits(
        "IBX1044",
        span,
        format!("Cannot {detail} write-only `Out<T>` parameter `{pname}`"),
        "`Out<T>` parameters are strictly write-only and may contain uninitialized caller memory.",
        format!("Write only to `{pname}` (or pass it to an `Out<T>` callee parameter), or declare `{pname}: InOut<...>` if contents are read."),
        contract_edits,
    );
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

fn contains_ident_word(haystack: &str, word: &str) -> bool {
    let hb = haystack.as_bytes();
    let wb = word.as_bytes();
    if wb.is_empty() || hb.len() < wb.len() {
        return false;
    }
    let mut pos = 0;
    while let Some(rel) = haystack[pos..].find(word) {
        let abs = pos + rel;
        let left_ok = abs == 0 || !is_ident_byte(hb[abs - 1]);
        let right_end = abs + wb.len();
        let right_ok = right_end == hb.len() || !is_ident_byte(hb[right_end]);
        if left_ok && right_ok {
            return true;
        }
        pos = abs + 1;
    }
    false
}

/// Build an edit adding `symbol` (or `type symbol`) to an existing `import { ... } from "@ibex/prelude"`
/// clause when not already imported (`LLP 0026.002` §2.5).
pub(crate) fn build_prelude_import_edit(src: &str, symbol: &str, is_type: bool) -> Option<TextEdit> {
    let mod_pos = src
        .find("\"@ibex/prelude\"")
        .or_else(|| src.find("'@ibex/prelude'"))?;
    let line_start = src[..mod_pos].rfind('\n').map_or(0, |i| i + 1);
    let import_slice = &src[line_start..mod_pos];
    if !import_slice.trim_start().starts_with("import") {
        return None;
    }
    let open_rel = import_slice.find('{')?;
    let close_rel = import_slice[open_rel + 1..].find('}')? + open_rel + 1;
    let inner = &import_slice[open_rel + 1..close_rel];
    if contains_ident_word(inner, symbol) {
        return None;
    }
    let trimmed_end = inner.trim_end();
    let insert_abs = (line_start + open_rel + 1 + trimmed_end.len()) as u32;
    let entry = if is_type {
        format!("type {symbol}")
    } else {
        symbol.to_owned()
    };
    let replacement = if trimmed_end.is_empty() {
        format!(" {entry} ")
    } else if trimmed_end.ends_with(',') {
        format!(" {entry}")
    } else {
        format!(", {entry}")
    };
    Some(TextEdit {
        start: insert_abs,
        end: insert_abs,
        replacement,
    })
}

fn build_out_to_inout_edits(src: &str, decl: &LocalDecl) -> Vec<TextEdit> {
    let Some((s, e)) = decl.ty_span else {
        return Vec::new();
    };
    let Some(ty_txt) = src.get(s as usize..e as usize) else {
        return Vec::new();
    };
    let trimmed = ty_txt.trim_start();
    let ws = ty_txt.len() - trimmed.len();
    if !trimmed.starts_with("Out<") && !trimmed.starts_with("Out ") {
        return Vec::new();
    }
    let out_start = s + ws as u32;
    let mut edits = vec![TextEdit {
        start: out_start,
        end: out_start + 3,
        replacement: "InOut".to_owned(),
    }];
    if let Some(imp) = build_prelude_import_edit(src, "InOut", true) {
        edits.push(imp);
    }
    edits
}

fn find_counted_for_at_span(stmts: &[Stmt], span: u32) -> Option<&CountedFor> {
    for s in stmts {
        match s {
            Stmt::ForCounted(cf) => {
                if cf.span == span {
                    return Some(cf);
                }
                if let Some(found) = find_counted_for_at_span(&cf.body, span) {
                    return Some(found);
                }
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                if let Some(found) = find_counted_for_at_span(then_body, span) {
                    return Some(found);
                }
                if let Some(found) = find_counted_for_at_span(else_body, span) {
                    return Some(found);
                }
            }
            Stmt::While { body, .. } => {
                if let Some(found) = find_counted_for_at_span(body, span) {
                    return Some(found);
                }
            }
            Stmt::SwitchUnion {
                arms, default_body, ..
            } => {
                for a in arms {
                    if let Some(found) = find_counted_for_at_span(&a.body, span) {
                        return Some(found);
                    }
                }
                if let Some(found) = find_counted_for_at_span(default_body, span) {
                    return Some(found);
                }
            }
            Stmt::SwitchInt {
                arms, default_body, ..
            } => {
                for (_, b) in arms {
                    if let Some(found) = find_counted_for_at_span(b, span) {
                        return Some(found);
                    }
                }
                if let Some(found) = find_counted_for_at_span(default_body, span) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    None
}

fn expr_implies_local_nonneg(e: &Expr, target: LocalId) -> bool {
    match &e.kind {
        ExprKind::Bin {
            op: BinOp::And,
            left,
            right,
        } => expr_implies_local_nonneg(left, target) || expr_implies_local_nonneg(right, target),
        ExprKind::Bin {
            op: BinOp::Ge,
            left,
            right,
        } => {
            matches!((&left.kind, &right.kind), (ExprKind::Local(l), ExprKind::LitI32(c)) if *l == target && *c >= 0)
        }
        ExprKind::Bin {
            op: BinOp::Gt,
            left,
            right,
        } => {
            matches!((&left.kind, &right.kind), (ExprKind::Local(l), ExprKind::LitI32(c)) if *l == target && *c >= -1)
        }
        ExprKind::Bin {
            op: BinOp::Le,
            left,
            right,
        } => {
            matches!((&left.kind, &right.kind), (ExprKind::LitI32(c), ExprKind::Local(l)) if *l == target && *c >= 0)
        }
        ExprKind::Bin {
            op: BinOp::Lt,
            left,
            right,
        } => {
            matches!((&left.kind, &right.kind), (ExprKind::LitI32(c), ExprKind::Local(l)) if *l == target && *c >= -1)
        }
        _ => false,
    }
}

fn expr_contradicts_local_nonneg(e: &Expr, target: LocalId) -> bool {
    match &e.kind {
        ExprKind::Bin {
            op: BinOp::And,
            left,
            right,
        } => {
            expr_contradicts_local_nonneg(left, target)
                || expr_contradicts_local_nonneg(right, target)
        }
        ExprKind::Bin {
            op: BinOp::Lt,
            left,
            right,
        } => {
            matches!((&left.kind, &right.kind), (ExprKind::Local(l), ExprKind::LitI32(c)) if *l == target && *c <= 0)
        }
        ExprKind::Bin {
            op: BinOp::Le,
            left,
            right,
        } => {
            matches!((&left.kind, &right.kind), (ExprKind::Local(l), ExprKind::LitI32(c)) if *l == target && *c < 0)
        }
        _ => false,
    }
}

/// Build opt-in `--fix-contracts` edits inserting missing parameter `requires(...)` bounds for an
/// offset-0 upward strict-`<` `CountedFor` hoisted-bounds failure (`LLP 0026.002` §2.5).
/// Never fires on `i <= len` (`02`), non-zero offsets like `buf[i + 1]` (`14`), or contradictory specs.
pub(crate) fn build_hoisted_requires_contract_edits_at_span(
    func: &Function,
    loop_span: u32,
    src: &str,
) -> Vec<TextEdit> {
    let Some(cf) = find_counted_for_at_span(&func.body, loop_span) else {
        return Vec::new();
    };
    if cf.step <= 0 || cf.inclusive {
        return Vec::new();
    }
    if !matches!(cf.init.kind, ExprKind::LitI32(0) | ExprKind::LitU32(0)) {
        return Vec::new();
    }
    let ExprKind::Local(lim_local) = cf.limit.kind else {
        return Vec::new();
    };
    let lim_decl = &func.locals[lim_local.0 as usize];
    if !lim_decl.is_param || lim_decl.ty != Ty::I32 {
        return Vec::new();
    }
    if lim_decl.range.is_some_and(|(_, hi)| hi < 0) {
        return Vec::new();
    }
    let mut unproved_bufs: Vec<LocalId> = Vec::new();
    for (bi, &bref) in cf.cert.hoisted_bufs.iter().enumerate() {
        let proved = cf.cert.hoisted_guard_proved.get(bi).copied().unwrap_or(false);
        if proved {
            continue;
        }
        let max_off = cf.cert.hoisted_max_off.get(bi).copied().unwrap_or(0);
        if max_off != 0 {
            return Vec::new();
        }
        let BufRef::Local(buf_l) = bref else {
            return Vec::new();
        };
        if !func.locals[buf_l.0 as usize].is_param {
            return Vec::new();
        }
        if !unproved_bufs.contains(&buf_l) {
            unproved_bufs.push(buf_l);
        }
    }
    if unproved_bufs.is_empty() {
        return Vec::new();
    }

    let mut has_nonneg = lim_decl.range.is_some_and(|(lo, _)| lo >= 0);
    for s in &func.body {
        match s {
            Stmt::Contract {
                kind: ContractKind::Requires,
                cond,
                ..
            } => {
                if expr_contradicts_local_nonneg(cond, lim_local) {
                    return Vec::new();
                }
                if expr_implies_local_nonneg(cond, lim_local) {
                    has_nonneg = true;
                }
            }
            Stmt::Contract {
                kind: ContractKind::Ensures,
                ..
            } => {}
            _ => break,
        }
    }

    let mut clauses = Vec::new();
    if !has_nonneg {
        clauses.push(format!("{} >= 0", lim_decl.name));
    }
    for buf_l in unproved_bufs {
        clauses.push(format!(
            "{} <= {}.length",
            lim_decl.name, func.locals[buf_l.0 as usize].name
        ));
    }
    let anchor = func.body_open_brace_end;
    if (anchor as usize) > src.len() {
        return Vec::new();
    }
    // Derive indentation from the line containing `anchor` (fallback: 4 spaces).
    let line_start = src[..anchor as usize].rfind('\n').map_or(0, |i| i + 1);
    let indent: String = src[line_start..anchor as usize]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let eff_indent = if indent.is_empty() { "    " } else { indent.as_str() };
    let mut edits = vec![TextEdit {
        start: anchor,
        end: anchor,
        replacement: format!("\n{eff_indent}requires({});", clauses.join(" && ")),
    }];
    if let Some(imp) = build_prelude_import_edit(src, "requires", false) {
        edits.push(imp);
    }
    edits
}

fn check_out_expr(
    module: &Module,
    e: &Expr,
    out_params: &BTreeSet<LocalId>,
    roots: &BTreeMap<LocalId, RootSet>,
    diags: &mut DiagBag,
    func: &Function,
) {
    match &e.kind {
        ExprKind::IndexGet { buf, index, .. }
        | ExprKind::BinaryRead { buf, offset: index, .. }
        | ExprKind::SimdLoad { buf, index, .. } => {
            if let Some(p) = expr_out_param_root(buf, out_params, roots) {
                emit_out_read_error(diags, func, p, e.span, "read from");
            }
            check_out_expr(module, buf, out_params, roots, diags, func);
            check_out_expr(module, index, out_params, roots, diags, func);
        }
        ExprKind::BufFormatWrite {
            kind,
            buf,
            offset,
            value,
            ..
        } => {
            if !matches!(buf.kind, ExprKind::Local(_)) {
                check_out_expr(module, buf, out_params, roots, diags, func);
            }
            check_out_expr(module, offset, out_params, roots, diags, func);
            if matches!(kind, crate::ir::BufFormatKind::Bytes | crate::ir::BufFormatKind::JsonStr)
                && let Some(p) = expr_out_param_root(value, out_params, roots)
            {
                emit_out_read_error(diags, func, p, value.span, "read bytes from");
            }
            check_out_expr(module, value, out_params, roots, diags, func);
        }
        ExprKind::OpenSlab { bytes: arg, .. } => {
            if let Some(p) = expr_out_param_root(arg, out_params, roots) {
                emit_out_read_error(diags, func, p, e.span, "read slab from");
            }
            check_out_expr(module, arg, out_params, roots, diags, func);
        }
        ExprKind::StrSlice { base, start, end, .. }
        | ExprKind::ParseF64 {
            buf: base,
            start,
            end,
            ..
        } => {
            if let Some(p) = expr_out_param_root(base, out_params, roots) {
                emit_out_read_error(diags, func, p, e.span, "read bytes from");
            }
            check_out_expr(module, base, out_params, roots, diags, func);
            check_out_expr(module, start, out_params, roots, diags, func);
            check_out_expr(module, end, out_params, roots, diags, func);
        }
        ExprKind::StrOp { args, .. } => {
            for a in args {
                if let Some(p) = expr_out_param_root(a, out_params, roots) {
                    emit_out_read_error(diags, func, p, a.span, "read bytes from");
                }
                check_out_expr(module, a, out_params, roots, diags, func);
            }
        }
        ExprKind::Call { callee, args } => {
            let cf = &module.functions[callee.0 as usize];
            for (idx, a) in args.iter().enumerate() {
                if let Some(p) = expr_out_param_root(a, out_params, roots) {
                    let callee_is_out = cf
                        .params
                        .get(idx)
                        .is_some_and(|&pid| cf.locals[pid.0 as usize].param_mode == crate::types::ParamMode::Out);
                    if !callee_is_out {
                        emit_out_read_error(
                            diags,
                            func,
                            p,
                            a.span,
                            &format!("pass to non-`Out<T>` parameter of `{}` from", cf.name),
                        );
                    }
                }
                check_out_expr(module, a, out_params, roots, diags, func);
            }
        }
        ExprKind::Bin { left, right, .. }
        | ExprKind::I53Bin { left, right, .. }
        | ExprKind::IntDiv { left, right, .. }
        | ExprKind::SlabAtField { slab: left, index: right, .. }
        | ExprKind::SlabRowRev { slab: left, index: right, .. }
        | ExprKind::ValueArrayPush { arr: left, value: right } => {
            check_out_expr(module, left, out_params, roots, diags, func);
            check_out_expr(module, right, out_params, roots, diags, func);
        }
        ExprKind::Un { arg, .. }
        | ExprKind::Cast { arg, .. }
        | ExprKind::Old(arg)
        | ExprKind::FieldGet { base: arg, .. }
        | ExprKind::UnionTag { base: arg, .. }
        | ExprKind::UnionFieldGet { base: arg, .. }
        | ExprKind::NewTypedArray { len: arg, .. }
        | ExprKind::NewValueArray { initial_cap: arg, .. }
        | ExprKind::ValueArrayPop { arr: arg }
        | ExprKind::ValueArrayClear { arr: arg }
        | ExprKind::RangedCheck { expr: arg, .. } => {
            check_out_expr(module, arg, out_params, roots, diags, func);
        }
        ExprKind::Quantifier { lo, hi, body, .. } => {
            check_out_expr(module, lo, out_params, roots, diags, func);
            check_out_expr(module, hi, out_params, roots, diags, func);
            check_out_expr(module, body, out_params, roots, diags, func);
        }
        ExprKind::Subarray { base, start, end, .. }
        | ExprKind::Clamp { val: base, lo: start, hi: end, .. } => {
            check_out_expr(module, base, out_params, roots, diags, func);
            check_out_expr(module, start, out_params, roots, diags, func);
            check_out_expr(module, end, out_params, roots, diags, func);
        }
        ExprKind::Ternary { cond, then_expr, else_expr } => {
            check_out_expr(module, cond, out_params, roots, diags, func);
            check_out_expr(module, then_expr, out_params, roots, diags, func);
            check_out_expr(module, else_expr, out_params, roots, diags, func);
        }
        ExprKind::Math { args, .. }
        | ExprKind::StructLit { fields: args, .. }
        | ExprKind::UnionLit { fields: args, .. }
        | ExprKind::SimdOp { args, .. } => {
            for a in args {
                check_out_expr(module, a, out_params, roots, diags, func);
            }
        }
        _ => {}
    }
}

fn check_out_stmts(
    module: &Module,
    stmts: &[Stmt],
    out_params: &BTreeSet<LocalId>,
    roots: &BTreeMap<LocalId, RootSet>,
    diags: &mut DiagBag,
    func: &Function,
) {
    for s in stmts {
        match s {
            Stmt::Contract { cond, .. } => {
                check_out_expr(module, cond, out_params, roots, diags, func);
            }
            Stmt::Let { init, .. }
            | Stmt::Assign { value: init, .. }
            | Stmt::ExprStmt { expr: init, .. } => {
                check_out_expr(module, init, out_params, roots, diags, func);
            }
            Stmt::IndexAssign { buf, index, value, .. }
            | Stmt::BinaryWrite { buf, offset: index, value, .. }
            | Stmt::SimdStore { buf, index, value, .. } => {
                if !matches!(buf.kind, ExprKind::Local(_)) {
                    check_out_expr(module, buf, out_params, roots, diags, func);
                }
                check_out_expr(module, index, out_params, roots, diags, func);
                check_out_expr(module, value, out_params, roots, diags, func);
            }
            Stmt::Sha256CompressBlock { state, src, offset, .. } => {
                if let Some(p) = expr_out_param_root(state, out_params, roots) {
                    emit_out_read_error(diags, func, p, state.span, "read-modify-write");
                }
                if let Some(p) = expr_out_param_root(src, out_params, roots) {
                    emit_out_read_error(diags, func, p, src.span, "read from");
                }
                check_out_expr(module, state, out_params, roots, diags, func);
                check_out_expr(module, src, out_params, roots, diags, func);
                check_out_expr(module, offset, out_params, roots, diags, func);
            }
            Stmt::If { cond, then_body, else_body, .. } => {
                check_out_expr(module, cond, out_params, roots, diags, func);
                check_out_stmts(module, then_body, out_params, roots, diags, func);
                check_out_stmts(module, else_body, out_params, roots, diags, func);
            }
            Stmt::While { cond, body, .. } => {
                check_out_expr(module, cond, out_params, roots, diags, func);
                check_out_stmts(module, body, out_params, roots, diags, func);
            }
            Stmt::ForCounted(cf) => {
                check_out_expr(module, &cf.init, out_params, roots, diags, func);
                check_out_expr(module, &cf.limit, out_params, roots, diags, func);
                check_out_stmts(module, &cf.body, out_params, roots, diags, func);
            }
            Stmt::SwitchUnion { arms, default_body, .. } => {
                for a in arms {
                    check_out_stmts(module, &a.body, out_params, roots, diags, func);
                }
                check_out_stmts(module, default_body, out_params, roots, diags, func);
            }
            Stmt::SwitchInt { scrutinee, arms, default_body, .. } => {
                check_out_expr(module, scrutinee, out_params, roots, diags, func);
                for (_, b) in arms {
                    check_out_stmts(module, b, out_params, roots, diags, func);
                }
                check_out_stmts(module, default_body, out_params, roots, diags, func);
            }
            Stmt::Return { value: Some(v), .. } | Stmt::Fail { code: v, .. } => {
                check_out_expr(module, v, out_params, roots, diags, func);
            }
            Stmt::Print { args, .. } => {
                for a in args {
                    check_out_expr(module, a, out_params, roots, diags, func);
                }
            }
            Stmt::Return { value: None, .. } | Stmt::Break { .. } | Stmt::Continue { .. } => {}
        }
    }
}
