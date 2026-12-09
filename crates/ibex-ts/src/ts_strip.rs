//! Pure-Rust zero-Node TypeScript type stripper, `.d.ts` generator, and `@ibex/{prelude,std}` package writer.
//!
//! @ref LLP 0020.028#51-ibex3c---ibx---init-dir-cratesibex-compiler-clisrcibx_initrs--cratesibex-tssrcts_striprs — zero-Node Oxc AST stripping & module-form prelude `.d.ts`

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use oxc_allocator::Allocator;
use oxc_ast::ast::*;
use oxc_parser::{ParseOptions, Parser};
use oxc_span::{GetSpan, SourceType, Span};

use crate::prelude_js::IBEX_TS_PRELUDE_JS;
use crate::std_embed::ALL_STD_MODULES;
use crate::types::IBEX_TS_PRELUDE_DTS;

const PKG_VERSION: &str = "0.12.0";

/// Strip TypeScript type syntax from `src`, emitting valid ES module JavaScript
/// while preserving exact byte offsets and line numbers (spaces replace stripped tokens).
pub fn strip_ts_types_to_esm(src: &str) -> Result<String, String> {
    let alloc = Allocator::default();
    let parsed = Parser::new(&alloc, src, SourceType::ts())
        .with_options(ParseOptions::default())
        .parse();
    if !parsed.diagnostics.is_empty() {
        let msgs: Vec<String> = parsed.diagnostics.iter().map(|e| e.to_string()).collect();
        return Err(format!("TypeScript parse error(s): {}", msgs.join("; ")));
    }
    let mut strip = Stripper {
        src: src.as_bytes(),
        ranges: Vec::new(),
    };
    strip.visit_stmts(&parsed.program.body);
    let out = apply_blank_ranges(src, &mut strip.ranges);
    // Sanity-check that the stripped output parses cleanly as standard ESM JS.
    let js_alloc = Allocator::default();
    let js_parsed = Parser::new(&js_alloc, &out, SourceType::mjs())
        .with_options(ParseOptions::default())
        .parse();
    if !js_parsed.diagnostics.is_empty() {
        let msgs: Vec<String> = js_parsed.diagnostics.iter().map(|e| e.to_string()).collect();
        return Err(format!(
            "internal type-strip error (invalid ESM output): {}",
            msgs.join("; ")
        ));
    }
    Ok(out)
}

/// Emit a `tsc --strict`-valid ambient `.d.ts` declaration file from an `.ibx.ts` module source,
/// preserving generic type parameters (`Option<T>`, `some<T>`) and `as const` literal objects.
pub fn emit_source_dts(src: &str) -> Result<String, String> {
    let alloc = Allocator::default();
    let parsed = Parser::new(&alloc, src, SourceType::ts())
        .with_options(ParseOptions::default())
        .parse();
    if !parsed.diagnostics.is_empty() {
        let msgs: Vec<String> = parsed.diagnostics.iter().map(|e| e.to_string()).collect();
        return Err(format!("TypeScript parse error(s): {}", msgs.join("; ")));
    }
    let mut body = String::with_capacity(src.len() / 2 + 128);
    let mut imports: Vec<&ImportDeclaration<'_>> = Vec::new();
    for stmt in &parsed.program.body {
        match stmt {
            Statement::ImportDeclaration(imp) => {
                imports.push(imp);
            }
            Statement::TSTypeAliasDeclaration(d) => {
                body.push_str(slice_span(src, d.span));
                body.push('\n');
            }
            Statement::TSInterfaceDeclaration(d) => {
                body.push_str(slice_span(src, d.span));
                body.push('\n');
            }
            Statement::ExportDeclaration(exp) => {
                emit_dts_export_decl(exp, src, &mut body);
            }
            Statement::ExportNamedDeclaration(exp) => {
                body.push_str(slice_span(src, exp.span));
                body.push('\n');
            }
            Statement::ExportAllDeclaration(exp) => {
                body.push_str(slice_span(src, exp.span));
                body.push('\n');
            }
            _ => {}
        }
    }
    let mut out = String::with_capacity(body.len() + 128);
    for imp in imports {
        emit_dts_import(imp, src, &body, &mut out);
    }
    out.push_str(&body);
    Ok(out)
}

/// Derive a module-form `@ibex/prelude/index.d.ts` (with `export` declarations so `tsc`
/// does not fail with `TS2306: not a module`) directly from `IBEX_TS_PRELUDE_DTS`.
pub fn prelude_module_dts() -> String {
    let mut out = String::with_capacity(IBEX_TS_PRELUDE_DTS.len() + 1024);
    for line in IBEX_TS_PRELUDE_DTS.lines() {
        if line.starts_with("type ")
            || line.starts_with("interface ")
            || line.starts_with("declare function ")
            || line.starts_with("declare const ValueArray")
        {
            out.push_str("export ");
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Write `@ibex/prelude` and `@ibex/std` packages under `packages_root`
/// (e.g. `<dir>/node_modules` or `<dir>/.ibex/packages`), returning every written file path.
pub fn write_ibex_packages(packages_root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut written = Vec::new();
    let scope_dir = packages_root.join("@ibex");
    let prelude_dir = scope_dir.join("prelude");
    let std_dir = scope_dir.join("std");
    std::fs::create_dir_all(&prelude_dir)
        .map_err(|e| format!("failed to create `{}`: {e}", prelude_dir.display()))?;
    std::fs::create_dir_all(&std_dir)
        .map_err(|e| format!("failed to create `{}`: {e}", std_dir.display()))?;

    // 1. `@ibex/prelude`
    let prelude_pkg = format!(
        "{{\n  \"name\": \"@ibex/prelude\",\n  \"version\": \"{PKG_VERSION}\",\n  \"type\": \"module\",\n  \"types\": \"./index.d.ts\",\n  \"exports\": {{\n    \".\": {{\n      \"types\": \"./index.d.ts\",\n      \"default\": \"./index.mjs\"\n    }}\n  }}\n}}\n"
    );
    write_and_track(&prelude_dir.join("package.json"), &prelude_pkg, &mut written)?;
    write_and_track(
        &prelude_dir.join("index.d.ts"),
        &prelude_module_dts(),
        &mut written,
    )?;
    write_and_track(
        &prelude_dir.join("index.mjs"),
        IBEX_TS_PRELUDE_JS,
        &mut written,
    )?;

    // 2. `@ibex/std`
    let mut exports_json = String::new();
    for (idx, (spec, src)) in ALL_STD_MODULES.iter().enumerate() {
        let name = spec.strip_prefix("@ibex/std/").unwrap_or(spec);
        let mjs = strip_ts_types_to_esm(src)
            .map_err(|e| format!("failed to strip `{spec}`: {e}"))?;
        let dts = emit_source_dts(src)
            .map_err(|e| format!("failed to emit `.d.ts` for `{spec}`: {e}"))?;
        write_and_track(&std_dir.join(format!("{name}.mjs")), &mjs, &mut written)?;
        write_and_track(&std_dir.join(format!("{name}.d.ts")), &dts, &mut written)?;
        if idx > 0 {
            exports_json.push_str(",\n");
        }
        let _ = write!(
            exports_json,
            "    \"./{name}\": {{\n      \"types\": \"./{name}.d.ts\",\n      \"default\": \"./{name}.mjs\"\n    }}"
        );
    }
    let std_pkg = format!(
        "{{\n  \"name\": \"@ibex/std\",\n  \"version\": \"{PKG_VERSION}\",\n  \"type\": \"module\",\n  \"exports\": {{\n{exports_json}\n  }}\n}}\n"
    );
    write_and_track(&std_dir.join("package.json"), &std_pkg, &mut written)?;
    Ok(written)
}

fn write_and_track(path: &Path, content: &str, written: &mut Vec<PathBuf>) -> Result<(), String> {
    std::fs::write(path, content)
        .map_err(|e| format!("failed to write `{}`: {e}", path.display()))?;
    written.push(path.to_path_buf());
    Ok(())
}

fn slice_span(src: &str, span: Span) -> &str {
    &src[span.start as usize..span.end as usize]
}

fn emit_dts_import(imp: &ImportDeclaration<'_>, src: &str, body_dts: &str, out: &mut String) {
    let Some(specs) = &imp.specifiers else {
        return;
    };
    let mut named: Vec<String> = Vec::new();
    for spec in specs {
        if let ImportDeclarationSpecifier::ImportSpecifier(s) = spec {
            let imp_name = s.imported.name().as_str();
            let loc_name = s.local.name.as_str();
            if !ident_occurs_in(body_dts, loc_name) {
                continue;
            }
            if imp_name == loc_name {
                named.push(imp_name.to_owned());
            } else {
                named.push(format!("{imp_name} as {loc_name}"));
            }
        }
    }
    if named.is_empty() {
        return;
    }
    let source = slice_span(src, imp.source.span);
    let _ = writeln!(out, "import type {{ {} }} from {source};", named.join(", "));
}

fn ident_occurs_in(haystack: &str, ident: &str) -> bool {
    if ident.is_empty() {
        return false;
    }
    let bytes = haystack.as_bytes();
    let mut start = 0usize;
    while let Some(rel) = haystack[start..].find(ident) {
        let pos = start + rel;
        let end = pos + ident.len();
        let left_ok = pos == 0 || !is_ident_byte(bytes[pos - 1]);
        let right_ok = end == bytes.len() || !is_ident_byte(bytes[end]);
        if left_ok && right_ok {
            return true;
        }
        start = pos + 1;
    }
    false
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

fn emit_dts_export_decl(exp: &ExportDeclaration<'_>, src: &str, out: &mut String) {
    match &exp.declaration {
        Declaration::TSTypeAliasDeclaration(_) | Declaration::TSInterfaceDeclaration(_) => {
            out.push_str(slice_span(src, exp.span));
            out.push('\n');
        }
        Declaration::FunctionDeclaration(f) => {
            let header_end = f
                .body
                .as_ref()
                .map(|b| b.span.start as usize)
                .unwrap_or(f.span.end as usize);
            let header = src[f.span.start as usize..header_end].trim_end();
            let _ = writeln!(out, "export declare {header};");
        }
        Declaration::VariableDeclaration(v) => {
            let kw = v.kind.as_str();
            for d in &v.declarations {
                let BindingPattern::BindingIdentifier(id) = &d.id else {
                    continue;
                };
                if let Some(ann) = &d.type_annotation {
                    let _ = writeln!(
                        out,
                        "export declare {kw} {}{};",
                        id.name,
                        slice_span(src, ann.span)
                    );
                } else if let Some(init) = &d.init {
                    let ty = infer_const_dts_type(init, src);
                    let _ = writeln!(out, "export declare {kw} {}: {ty};", id.name);
                }
            }
        }
        _ => {}
    }
}

fn infer_const_dts_type(expr: &Expression<'_>, src: &str) -> String {
    match expr {
        Expression::TSAsExpression(a) => infer_const_dts_type(&a.expression, src),
        Expression::ParenthesizedExpression(p) => infer_const_dts_type(&p.expression, src),
        Expression::NumericLiteral(n) => slice_span(src, n.span).to_owned(),
        Expression::BooleanLiteral(b) => if b.value { "true" } else { "false" }.to_owned(),
        Expression::StringLiteral(s) => slice_span(src, s.span).to_owned(),
        Expression::UnaryExpression(u) if u.operator == UnaryOperator::UnaryNegation => {
            if let Expression::NumericLiteral(n) = &u.argument {
                return format!("-{}", slice_span(src, n.span));
            }
            "number".to_owned()
        }
        Expression::ObjectExpression(obj) => {
            let mut s = String::from("{\n");
            for prop in &obj.properties {
                if let ObjectPropertyKind::ObjectProperty(p) = prop {
                    let key = slice_span(src, p.key.span());
                    let val_ty = infer_const_dts_type(&p.value, src);
                    let _ = writeln!(s, "  readonly {key}: {val_ty};");
                }
            }
            s.push('}');
            s
        }
        _ => "unknown".to_owned(),
    }
}

struct Stripper<'a> {
    src: &'a [u8],
    ranges: Vec<(usize, usize)>,
}

impl<'a> Stripper<'a> {
    fn blank(&mut self, span: Span) {
        let s = span.start as usize;
        let e = span.end as usize;
        if s < e {
            self.ranges.push((s, e));
        }
    }

    fn blank_range(&mut self, start: usize, end: usize) {
        if start < end {
            self.ranges.push((start, end));
        }
    }

    fn blank_with_trailing_comma(&mut self, span: Span) {
        let s = span.start as usize;
        let mut e = span.end as usize;
        let mut scan = e;
        while scan < self.src.len() && self.src[scan].is_ascii_whitespace() {
            scan += 1;
        }
        if scan < self.src.len() && self.src[scan] == b',' {
            e = scan + 1;
        }
        self.blank_range(s, e);
    }

    fn visit_stmts(&mut self, stmts: &[Statement<'_>]) {
        for s in stmts {
            self.visit_stmt(s);
        }
    }

    fn visit_stmt(&mut self, stmt: &Statement<'_>) {
        match stmt {
            Statement::TSTypeAliasDeclaration(d) => self.blank(d.span),
            Statement::TSInterfaceDeclaration(d) => self.blank(d.span),
            Statement::TSNamespaceDeclaration(d) => self.blank(d.span),
            Statement::TSImportEqualsDeclaration(d) => self.blank(d.span),
            Statement::ImportDeclaration(imp) => {
                if imp.import_kind.is_type() {
                    self.blank(imp.span);
                    return;
                }
                if let Some(specs) = &imp.specifiers
                    && !specs.is_empty()
                {
                    let all_type = specs.iter().all(|sp| {
                        matches!(
                            sp,
                            ImportDeclarationSpecifier::ImportSpecifier(s) if s.import_kind.is_type()
                        )
                    });
                    if all_type {
                        self.blank(imp.span);
                    } else {
                        for sp in specs {
                            if let ImportDeclarationSpecifier::ImportSpecifier(s) = sp
                                && s.import_kind.is_type()
                            {
                                self.blank_with_trailing_comma(s.span);
                            }
                        }
                    }
                }
            }
            Statement::ExportDeclaration(exp) => match &exp.declaration {
                Declaration::TSTypeAliasDeclaration(_)
                | Declaration::TSInterfaceDeclaration(_)
                | Declaration::TSNamespaceDeclaration(_)
                | Declaration::TSImportEqualsDeclaration(_) => {
                    self.blank(exp.span);
                }
                Declaration::FunctionDeclaration(f) if f.body.is_none() || f.declare => {
                    self.blank(exp.span);
                }
                Declaration::VariableDeclaration(v) if v.declare => {
                    self.blank(exp.span);
                }
                Declaration::ClassDeclaration(c) if c.declare => {
                    self.blank(exp.span);
                }
                decl => self.visit_decl(decl),
            },
            Statement::ExportNamedDeclaration(exp) => {
                if exp.export_kind.is_type() {
                    self.blank(exp.span);
                    return;
                }
                if !exp.specifiers.is_empty() {
                    let all_type = exp.specifiers.iter().all(|s| s.export_kind.is_type());
                    if all_type {
                        self.blank(exp.span);
                    } else {
                        for sp in &exp.specifiers {
                            if sp.export_kind.is_type() {
                                self.blank_with_trailing_comma(sp.span);
                            }
                        }
                    }
                }
            }
            Statement::ExportDefaultDeclaration(exp) => match &exp.declaration {
                ExportDefaultDeclarationKind::TSInterfaceDeclaration(_) => self.blank(exp.span),
                ExportDefaultDeclarationKind::FunctionDeclaration(f) => {
                    if f.body.is_none() || f.declare {
                        self.blank(exp.span);
                    } else {
                        self.visit_function(f);
                    }
                }
                ExportDefaultDeclarationKind::ClassDeclaration(c) => {
                    if c.declare {
                        self.blank(exp.span);
                    } else {
                        self.visit_class(c);
                    }
                }
                other => {
                    if let Some(e) = other.as_expression() {
                        self.visit_expr(e);
                    }
                }
            },
            Statement::ExportAllDeclaration(exp) => {
                if exp.export_kind.is_type() {
                    self.blank(exp.span);
                }
            }
            Statement::VariableDeclaration(v) => self.visit_var_decl(v),
            Statement::FunctionDeclaration(f) => {
                if f.body.is_none() || f.declare {
                    self.blank(f.span);
                } else {
                    self.visit_function(f);
                }
            }
            Statement::ClassDeclaration(c) => {
                if c.declare {
                    self.blank(c.span);
                } else {
                    self.visit_class(c);
                }
            }
            Statement::BlockStatement(b) => self.visit_stmts(&b.body),
            Statement::ExpressionStatement(e) => self.visit_expr(&e.expression),
            Statement::IfStatement(i) => {
                self.visit_expr(&i.test);
                self.visit_stmt(&i.consequent);
                if let Some(alt) = &i.alternate {
                    self.visit_stmt(alt);
                }
            }
            Statement::WhileStatement(w) => {
                self.visit_expr(&w.test);
                self.visit_stmt(&w.body);
            }
            Statement::DoWhileStatement(w) => {
                self.visit_stmt(&w.body);
                self.visit_expr(&w.test);
            }
            Statement::ForStatement(f) => {
                if let Some(init) = &f.init {
                    match init {
                        ForStatementInit::VariableDeclaration(v) => self.visit_var_decl(v),
                        other => {
                            if let Some(e) = other.as_expression() {
                                self.visit_expr(e);
                            }
                        }
                    }
                }
                if let Some(test) = &f.test {
                    self.visit_expr(test);
                }
                if let Some(update) = &f.update {
                    self.visit_expr(update);
                }
                self.visit_stmt(&f.body);
            }
            Statement::ForInStatement(f) => {
                if let ForStatementLeft::VariableDeclaration(v) = &f.left {
                    self.visit_var_decl(v);
                }
                self.visit_expr(&f.right);
                self.visit_stmt(&f.body);
            }
            Statement::ForOfStatement(f) => {
                if let ForStatementLeft::VariableDeclaration(v) = &f.left {
                    self.visit_var_decl(v);
                }
                self.visit_expr(&f.right);
                self.visit_stmt(&f.body);
            }
            Statement::SwitchStatement(s) => {
                self.visit_expr(&s.discriminant);
                for c in &s.cases {
                    if let Some(test) = &c.test {
                        self.visit_expr(test);
                    }
                    self.visit_stmts(&c.consequent);
                }
            }
            Statement::ReturnStatement(r) => {
                if let Some(arg) = &r.argument {
                    self.visit_expr(arg);
                }
            }
            Statement::ThrowStatement(t) => self.visit_expr(&t.argument),
            Statement::TryStatement(t) => {
                self.visit_stmts(&t.block.body);
                if let Some(h) = &t.handler {
                    self.visit_stmts(&h.body.body);
                }
                if let Some(f) = &t.finalizer {
                    self.visit_stmts(&f.body);
                }
            }
            Statement::LabeledStatement(l) => self.visit_stmt(&l.body),
            Statement::WithStatement(w) => {
                self.visit_expr(&w.object);
                self.visit_stmt(&w.body);
            }
            _ => {}
        }
    }

    fn visit_decl(&mut self, decl: &Declaration<'_>) {
        match decl {
            Declaration::VariableDeclaration(v) => self.visit_var_decl(v),
            Declaration::FunctionDeclaration(f) => self.visit_function(f),
            Declaration::ClassDeclaration(c) => self.visit_class(c),
            _ => {}
        }
    }

    fn visit_var_decl(&mut self, v: &VariableDeclaration<'_>) {
        if v.declare {
            self.blank(v.span);
            return;
        }
        for d in &v.declarations {
            if d.definite {
                let start = d.id.span().end as usize;
                let end = d
                    .type_annotation
                    .as_ref()
                    .map(|a| a.span.start as usize)
                    .unwrap_or(d.span.end as usize);
                for (off, &b) in self.src[start..end].iter().enumerate() {
                    if b == b'!' {
                        self.blank_range(start + off, start + off + 1);
                        break;
                    }
                }
            }
            if let Some(ann) = &d.type_annotation {
                self.blank(ann.span);
            }
            self.visit_pattern(&d.id);
            if let Some(init) = &d.init {
                self.visit_expr(init);
            }
        }
    }

    fn visit_function(&mut self, f: &Function<'_>) {
        if let Some(tp) = &f.type_parameters {
            self.blank(tp.span);
        }
        if let Some(this_p) = &f.this_param {
            self.blank_with_trailing_comma(this_p.span);
        }
        self.visit_formal_params(&f.params);
        if let Some(rt) = &f.return_type {
            self.blank(rt.span);
        }
        if let Some(body) = &f.body {
            self.visit_stmts(&body.statements);
        }
    }

    fn visit_formal_params(&mut self, params: &FormalParameters<'_>) {
        for p in &params.items {
            if p.optional {
                let start = p.pattern.span().end as usize;
                let end = p
                    .type_annotation
                    .as_ref()
                    .map(|a| a.span.start as usize)
                    .unwrap_or(p.span.end as usize);
                for (off, &b) in self.src[start..end].iter().enumerate() {
                    if b == b'?' {
                        self.blank_range(start + off, start + off + 1);
                        break;
                    }
                }
            }
            if let Some(ann) = &p.type_annotation {
                self.blank(ann.span);
            }
            self.visit_pattern(&p.pattern);
            if let Some(init) = &p.initializer {
                self.visit_expr(init);
            }
        }
        if let Some(rest) = &params.rest {
            if let Some(ann) = &rest.type_annotation {
                self.blank(ann.span);
            }
            self.visit_pattern(&rest.rest.argument);
        }
    }

    fn visit_pattern(&mut self, pat: &BindingPattern<'_>) {
        match pat {
            BindingPattern::ObjectPattern(o) => {
                for p in &o.properties {
                    self.visit_pattern(&p.value);
                }
                if let Some(r) = &o.rest {
                    self.visit_pattern(&r.argument);
                }
            }
            BindingPattern::ArrayPattern(a) => {
                for el in a.elements.iter().flatten() {
                    self.visit_pattern(el);
                }
                if let Some(r) = &a.rest {
                    self.visit_pattern(&r.argument);
                }
            }
            BindingPattern::AssignmentPattern(a) => {
                self.visit_pattern(&a.left);
                self.visit_expr(&a.right);
            }
            BindingPattern::BindingIdentifier(_) => {}
        }
    }

    fn visit_class(&mut self, c: &Class<'_>) {
        if let Some(tp) = &c.type_parameters {
            self.blank(tp.span);
        }
        if let Some(hc) = &c.heritage {
            self.visit_expr(&hc.expression);
            if let Some(stp) = &hc.type_arguments {
                self.blank(stp.span);
            }
        }
        for imp in &c.implements {
            self.blank(imp.span);
        }
        for el in &c.body.body {
            match el {
                ClassElement::MethodDefinition(m) => self.visit_function(&m.value),
                ClassElement::PropertyDefinition(p) => {
                    if let Some(ann) = &p.type_annotation {
                        self.blank(ann.span);
                    }
                    if let Some(v) = &p.value {
                        self.visit_expr(v);
                    }
                }
                ClassElement::StaticBlock(b) => self.visit_stmts(&b.body),
                ClassElement::TSIndexSignature(i) => self.blank(i.span),
                ClassElement::AccessorProperty(a) => {
                    if let Some(ann) = &a.type_annotation {
                        self.blank(ann.span);
                    }
                    if let Some(v) = &a.value {
                        self.visit_expr(v);
                    }
                }
            }
        }
    }

    fn visit_expr(&mut self, expr: &Expression<'_>) {
        match expr {
            Expression::TSAsExpression(a) => {
                self.visit_expr(&a.expression);
                self.blank_range(a.expression.span().end as usize, a.span.end as usize);
            }
            Expression::TSSatisfiesExpression(s) => {
                self.visit_expr(&s.expression);
                self.blank_range(s.expression.span().end as usize, s.span.end as usize);
            }
            Expression::TSNonNullExpression(n) => {
                self.visit_expr(&n.expression);
                self.blank_range(n.expression.span().end as usize, n.span.end as usize);
            }
            Expression::TSTypeAssertion(t) => {
                self.blank_range(t.span.start as usize, t.expression.span().start as usize);
                self.visit_expr(&t.expression);
            }
            Expression::TSInstantiationExpression(i) => {
                self.visit_expr(&i.expression);
                self.blank(i.type_arguments.span);
            }
            Expression::ArrowFunctionExpression(a) => {
                if let Some(tp) = &a.type_parameters {
                    self.blank(tp.span);
                }
                self.visit_formal_params(&a.params);
                if let Some(rt) = &a.return_type {
                    self.blank(rt.span);
                }
                match &a.body {
                    ArrowFunctionBody::FunctionBody(fb) => self.visit_stmts(&fb.statements),
                    other => {
                        if let Some(e) = other.as_expression() {
                            self.visit_expr(e);
                        }
                    }
                }
            }
            Expression::FunctionExpression(f) => self.visit_function(f),
            Expression::ClassExpression(c) => self.visit_class(c),
            Expression::CallExpression(c) => {
                self.visit_expr(&c.callee);
                if let Some(ta) = &c.type_arguments {
                    self.blank(ta.span);
                }
                for arg in &c.arguments {
                    self.visit_arg(arg);
                }
            }
            Expression::NewExpression(n) => {
                self.visit_expr(&n.callee);
                if let Some(ta) = &n.type_arguments {
                    self.blank(ta.span);
                }
                for arg in &n.arguments {
                    self.visit_arg(arg);
                }
            }
            Expression::TaggedTemplateExpression(t) => {
                self.visit_expr(&t.tag);
                if let Some(ta) = &t.type_arguments {
                    self.blank(ta.span);
                }
                for e in &t.quasi.expressions {
                    self.visit_expr(e);
                }
            }
            Expression::TemplateLiteral(t) => {
                for e in &t.expressions {
                    self.visit_expr(e);
                }
            }
            Expression::ArrayExpression(a) => {
                for el in &a.elements {
                    match el {
                        ArrayExpressionElement::SpreadElement(s) => self.visit_expr(&s.argument),
                        ArrayExpressionElement::Elision(_) => {}
                        other => {
                            if let Some(e) = other.as_expression() {
                                self.visit_expr(e);
                            }
                        }
                    }
                }
            }
            Expression::ObjectExpression(o) => {
                for prop in &o.properties {
                    match prop {
                        ObjectPropertyKind::ObjectProperty(p) => {
                            if p.computed
                                && let Some(e) = p.key.as_expression()
                            {
                                self.visit_expr(e);
                            }
                            self.visit_expr(&p.value);
                        }
                        ObjectPropertyKind::SpreadProperty(s) => self.visit_expr(&s.argument),
                    }
                }
            }
            Expression::BinaryExpression(b) => {
                self.visit_expr(&b.left);
                self.visit_expr(&b.right);
            }
            Expression::LogicalExpression(l) => {
                self.visit_expr(&l.left);
                self.visit_expr(&l.right);
            }
            Expression::UnaryExpression(u) => self.visit_expr(&u.argument),
            Expression::UpdateExpression(_) => {}
            Expression::AssignmentExpression(a) => {
                self.visit_assign_target(&a.left);
                self.visit_expr(&a.right);
            }
            Expression::ConditionalExpression(c) => {
                self.visit_expr(&c.test);
                self.visit_expr(&c.consequent);
                self.visit_expr(&c.alternate);
            }
            Expression::SequenceExpression(s) => {
                for e in &s.expressions {
                    self.visit_expr(e);
                }
            }
            Expression::ParenthesizedExpression(p) => self.visit_expr(&p.expression),
            Expression::AwaitExpression(a) => self.visit_expr(&a.argument),
            Expression::YieldExpression(y) => {
                if let Some(a) = &y.argument {
                    self.visit_expr(a);
                }
            }
            Expression::ComputedMemberExpression(m) => {
                self.visit_expr(&m.object);
                self.visit_expr(&m.expression);
            }
            Expression::StaticMemberExpression(m) => self.visit_expr(&m.object),
            Expression::PrivateFieldExpression(m) => self.visit_expr(&m.object),
            Expression::ChainExpression(c) => match &c.expression {
                ChainElement::CallExpression(call) => {
                    self.visit_expr(&call.callee);
                    if let Some(ta) = &call.type_arguments {
                        self.blank(ta.span);
                    }
                    for arg in &call.arguments {
                        self.visit_arg(arg);
                    }
                }
                ChainElement::TSNonNullExpression(n) => {
                    self.visit_expr(&n.expression);
                    self.blank_range(n.expression.span().end as usize, n.span.end as usize);
                }
                ChainElement::ComputedMemberExpression(m) => {
                    self.visit_expr(&m.object);
                    self.visit_expr(&m.expression);
                }
                ChainElement::StaticMemberExpression(m) => self.visit_expr(&m.object),
                ChainElement::PrivateFieldExpression(m) => self.visit_expr(&m.object),
            },
            _ => {}
        }
    }

    fn visit_arg(&mut self, arg: &Argument<'_>) {
        match arg {
            Argument::SpreadElement(s) => self.visit_expr(&s.argument),
            other => {
                if let Some(e) = other.as_expression() {
                    self.visit_expr(e);
                }
            }
        }
    }

    fn visit_assign_target(&mut self, target: &AssignmentTarget<'_>) {
        match target {
            AssignmentTarget::ComputedMemberExpression(m) => {
                self.visit_expr(&m.object);
                self.visit_expr(&m.expression);
            }
            AssignmentTarget::StaticMemberExpression(m) => self.visit_expr(&m.object),
            AssignmentTarget::PrivateFieldExpression(m) => self.visit_expr(&m.object),
            AssignmentTarget::TSAsExpression(a) => {
                self.visit_expr(&a.expression);
                self.blank_range(a.expression.span().end as usize, a.span.end as usize);
            }
            AssignmentTarget::TSSatisfiesExpression(s) => {
                self.visit_expr(&s.expression);
                self.blank_range(s.expression.span().end as usize, s.span.end as usize);
            }
            AssignmentTarget::TSNonNullExpression(n) => {
                self.visit_expr(&n.expression);
                self.blank_range(n.expression.span().end as usize, n.span.end as usize);
            }
            AssignmentTarget::TSTypeAssertion(t) => {
                self.blank_range(t.span.start as usize, t.expression.span().start as usize);
                self.visit_expr(&t.expression);
            }
            _ => {}
        }
    }
}

fn apply_blank_ranges(src: &str, ranges: &mut [(usize, usize)]) -> String {
    if ranges.is_empty() {
        return src.to_owned();
    }
    ranges.sort_unstable();
    let mut bytes = src.as_bytes().to_vec();
    let mut cur_end = 0usize;
    for &(s, e) in ranges.iter() {
        let start = s.max(cur_end).min(bytes.len());
        let end = e.min(bytes.len());
        for b in &mut bytes[start..end] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
        cur_end = cur_end.max(end);
    }
    String::from_utf8(bytes).expect("blanking ASCII spaces on Oxc spans preserves UTF-8")
}
