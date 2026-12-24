//! Multi-chunk classic script compilation (`IBXB` v1) for oversized Metro/RN bundles.
//!
//! Single `.ibc` (`IBC0`) modules use 16-bit function, atom, and template indices (up to
//! 65,536 entries per module). Large React Native / Metro bundles can exceed `max_functions`
//! or 65,536 functions in one file. Because Metro emits each module as a top-level `__d(...)`
//! call, splitting at top-level AST `__d(...)` statement boundaries packs the script into
//! sequential `.ibc` chunks inside an `IBXB` v1 container (see [`ibex_bc::bundle`]):
//!
//!   `b"IBXB"` | `version: u32 LE (= 1)` | `chunk_count: u32 LE` | (`chunk_len: u32 LE` | `chunk_bytes`)*
//!
//! Splitting contract:
//! - Boundaries are discovered from the Oxc AST (`program.body`) so `__d(` inside strings,
//!   template literals, comments, regexes, or nested blocks is never split.
//! - Split chunks are compiled with `shared_script_realm = true` so top-level `let`/`const`/`class`
//!   declarations stay visible across chunks via the VM's `GlobalDeclarativeRecord`.
//! - A top-level `"use strict"` directive and any inline `//# sourceMappingURL=data:...` map are
//!   propagated to every chunk while preserving original `filename` and bundle-relative line
//!   numbers via `line_offset`.
//! - Splitting is refused before any top-level statement introducing a script-hoisted `var` or
//!   `FunctionDeclaration` (including inside nested blocks, branches, loops, `switch`, `try`,
//!   `with`, or labels), and refused for scripts containing literal relative `import('./...')`
//!   expressions that require file-graph bundling.
//! - On line-delimited bundles (each `__d(...)` starting on its own line), line and column
//!   numbers match the unsplit script identically. If multiple `__d(...)` statements share a
//!   single line, line numbers are preserved across chunks while first-line columns restart at
//!   column 1 in each mid-line chunk.
//!
//! @ref LLP 0001#34-bytecode-isa-and-musttail-dispatch -- IBXB multi-chunk script splitting

use std::borrow::Cow;

pub use ibex_bc::{IBXB_HEADER_SIZE, IBXB_MAGIC, IBXB_VERSION, decode_ibxb, encode_ibxb};
use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Expression, ForStatementInit, ForStatementLeft, ImportExpression, Statement,
    VariableDeclarationKind,
};
use oxc_ast_visit::{Visit, walk};
use oxc_parser::Parser;
use oxc_span::{GetSpan, SourceType};

use crate::{CompileError, CompileOptions, compile_source, sourcemap::SourceMapV3};

/// Default target byte size per Metro chunk when splitting oversized scripts.
pub const DEFAULT_CHUNK_BYTES: usize = 3 * 1024 * 1024;

const USE_STRICT_PREFIX: &str = "\"use strict\";\n";

struct ScriptSplitPlan {
    boundaries: Vec<usize>,
    has_use_strict: bool,
}

fn is_metro_define_stmt(stmt: &Statement<'_>) -> bool {
    let Statement::ExpressionStatement(expr_stmt) = stmt else {
        return false;
    };
    let Expression::CallExpression(call) = &expr_stmt.expression else {
        return false;
    };
    matches!(&call.callee, Expression::Identifier(id) if id.name.as_str() == "__d")
}

/// Returns `true` if `stmt` introduces any script-hoisted `var` binding or runtime
/// `FunctionDeclaration` (including inside nested blocks, branches, loops, `switch`, `try`,
/// `with`, or labels, without descending into function, arrow, or class bodies).
fn stmt_introduces_hoisted_binding(stmt: &Statement<'_>) -> bool {
    match stmt {
        Statement::FunctionDeclaration(f) => !f.declare,
        Statement::VariableDeclaration(v) => v.kind == VariableDeclarationKind::Var,
        Statement::BlockStatement(b) => b.body.iter().any(stmt_introduces_hoisted_binding),
        Statement::IfStatement(i) => {
            stmt_introduces_hoisted_binding(&i.consequent)
                || i.alternate
                    .as_ref()
                    .is_some_and(stmt_introduces_hoisted_binding)
        }
        Statement::LabeledStatement(l) => stmt_introduces_hoisted_binding(&l.body),
        Statement::WithStatement(w) => stmt_introduces_hoisted_binding(&w.body),
        Statement::WhileStatement(w) => stmt_introduces_hoisted_binding(&w.body),
        Statement::DoWhileStatement(w) => stmt_introduces_hoisted_binding(&w.body),
        Statement::ForStatement(f) => {
            matches!(
                &f.init,
                Some(ForStatementInit::VariableDeclaration(v))
                    if v.kind == VariableDeclarationKind::Var
            ) || stmt_introduces_hoisted_binding(&f.body)
        }
        Statement::ForInStatement(f) => {
            matches!(
                &f.left,
                ForStatementLeft::VariableDeclaration(v)
                    if v.kind == VariableDeclarationKind::Var
            ) || stmt_introduces_hoisted_binding(&f.body)
        }
        Statement::ForOfStatement(f) => {
            matches!(
                &f.left,
                ForStatementLeft::VariableDeclaration(v)
                    if v.kind == VariableDeclarationKind::Var
            ) || stmt_introduces_hoisted_binding(&f.body)
        }
        Statement::SwitchStatement(s) => s
            .cases
            .iter()
            .any(|c| c.consequent.iter().any(stmt_introduces_hoisted_binding)),
        Statement::TryStatement(t) => {
            t.block.body.iter().any(stmt_introduces_hoisted_binding)
                || t.handler
                    .as_ref()
                    .is_some_and(|h| h.body.body.iter().any(stmt_introduces_hoisted_binding))
                || t.finalizer
                    .as_ref()
                    .is_some_and(|f| f.body.iter().any(stmt_introduces_hoisted_binding))
        }
        _ => false,
    }
}

struct RelativeDynamicImportFinder {
    found: bool,
}

impl<'a> Visit<'a> for RelativeDynamicImportFinder {
    fn visit_import_expression(&mut self, expr: &ImportExpression<'a>) {
        if self.found {
            return;
        }
        if let Expression::StringLiteral(lit) = &expr.source
            && lit.value.as_str().is_some_and(|s| s.starts_with('.'))
        {
            self.found = true;
            return;
        }
        walk::walk_import_expression(self, expr);
    }
}

/// Parse `source` as a classic script and collect safe top-level `__d(...)` split byte offsets
/// together with whether the script has a top-level `"use strict"` directive.
fn analyze_script_splits(
    source: &str,
    filename: &str,
    is_typescript: bool,
) -> Option<ScriptSplitPlan> {
    let mut source_type = SourceType::from_path(filename)
        .unwrap_or_default()
        .with_script(true);
    if is_typescript {
        source_type = source_type.with_typescript(true);
    }
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, source_type).parse();
    if !parsed.diagnostics.is_empty() {
        return None;
    }

    // Refuse splitting when literal relative `import('./...')` expressions are present,
    // since per-chunk `compile_source` does not run `compile_file`'s static dependency bundler.
    let mut rel_imports = RelativeDynamicImportFinder { found: false };
    rel_imports.visit_program(&parsed.program);
    if rel_imports.found {
        return None;
    }

    let has_use_strict = parsed
        .program
        .directives
        .iter()
        .any(|d| d.directive.as_str() == "use strict");

    // Never place a script-hoisted `var` or `FunctionDeclaration` (top-level or nested inside
    // blocks/branches/loops/switch/try/with/labels) after a split boundary, since earlier
    // chunks would lose script-level hoisting and observe ReferenceError / missing properties.
    let min_stmt_idx = parsed
        .program
        .body
        .iter()
        .rposition(stmt_introduces_hoisted_binding)
        .map_or(1, |idx| idx + 1);

    let bytes = source.as_bytes();
    let mut boundaries = Vec::new();
    for stmt in parsed.program.body.iter().skip(min_stmt_idx) {
        if !is_metro_define_stmt(stmt) {
            continue;
        }
        let mut off = stmt.span().start as usize;
        // If only spaces/tabs precede `__d(` on its line, split right after the preceding
        // newline so line 1 of the next chunk preserves the original column numbers.
        let mut line_start = off;
        while line_start > 0 && matches!(bytes[line_start - 1], b' ' | b'\t') {
            line_start -= 1;
        }
        if line_start > 0 && bytes[line_start - 1] == b'\n' {
            off = line_start;
        }
        if off > 0 && off < source.len() && boundaries.last() != Some(&off) {
            boundaries.push(off);
        }
    }
    Some(ScriptSplitPlan {
        boundaries,
        has_use_strict,
    })
}

fn split_ranges_from_boundaries(
    source_len: usize,
    boundaries: &[usize],
    max_chunk_bytes: usize,
) -> Option<Vec<(usize, usize)>> {
    if boundaries.is_empty() {
        return None;
    }
    let mut ranges = Vec::new();
    let mut chunk_start = 0usize;
    let mut last_boundary = 0usize;
    for &off in boundaries {
        if off - chunk_start > max_chunk_bytes && last_boundary > chunk_start {
            ranges.push((chunk_start, last_boundary));
            chunk_start = last_boundary;
        }
        last_boundary = off;
    }
    if source_len - chunk_start > max_chunk_bytes && last_boundary > chunk_start {
        ranges.push((chunk_start, last_boundary));
        chunk_start = last_boundary;
    }
    if chunk_start < source_len {
        ranges.push((chunk_start, source_len));
    }
    if ranges.len() > 1 { Some(ranges) } else { None }
}

/// Split a classic JS Metro bundle along top-level AST `__d(...)` statement boundaries into
/// chunks of roughly `max_chunk_bytes`.
pub fn split_metro_bundle_chunks(source: &str, max_chunk_bytes: usize) -> Option<Vec<&str>> {
    let plan = analyze_script_splits(source, "", false)?;
    let ranges = split_ranges_from_boundaries(source.len(), &plan.boundaries, max_chunk_bytes)?;
    Some(ranges.into_iter().map(|(s, e)| &source[s..e]).collect())
}

/// Returns `true` when `err` represents a per-module function/pool/string-id overflow that
/// splitting a classic script across multiple `.ibc` chunks can resolve.
pub fn is_pool_overflow_error(err: &CompileError) -> bool {
    err.diagnostics
        .iter()
        .any(|d| d.code == "E_TOO_MANY_FUNCTIONS")
        || err.message.contains("more than 65536")
        || err.message.contains("exceeding max_functions limit")
        || err.message.contains("exceeds 16-bit string id")
}

#[allow(clippy::too_many_arguments)]
fn compile_chunk_recursive(
    source: &str,
    start: usize,
    end: usize,
    inner_boundaries: &[usize],
    start_line: usize,
    has_use_strict: bool,
    base_options: &CompileOptions,
    out: &mut Vec<Vec<u8>>,
) -> Result<(), CompileError> {
    let mut opts = base_options.clone();
    opts.shared_script_realm = true;
    let needs_strict_prefix = start > 0 && has_use_strict;
    let prefix_lines = i32::from(needs_strict_prefix);
    let start_line_i32 = i32::try_from(start_line).unwrap_or(i32::MAX);
    opts.line_offset = base_options
        .line_offset
        .saturating_add(prefix_lines)
        .saturating_sub(start_line_i32);
    let part = &source[start..end];
    let chunk_src: Cow<'_, str> = if needs_strict_prefix {
        if opts.limits.max_source_bytes > 0 {
            opts.limits.max_source_bytes = opts
                .limits
                .max_source_bytes
                .saturating_add(USE_STRICT_PREFIX.len());
        }
        let mut prefixed = String::with_capacity(USE_STRICT_PREFIX.len() + part.len());
        prefixed.push_str(USE_STRICT_PREFIX);
        prefixed.push_str(part);
        Cow::Owned(prefixed)
    } else {
        Cow::Borrowed(part)
    };
    match compile_source(&chunk_src, &opts) {
        Ok(ibc) => {
            out.push(ibc);
            Ok(())
        }
        Err(err) if is_pool_overflow_error(&err) && !inner_boundaries.is_empty() => {
            let mid_idx = inner_boundaries.len() / 2;
            let mid = inner_boundaries[mid_idx];
            let mid_line = start_line
                + source[start..mid]
                    .bytes()
                    .filter(|&b| b == b'\n')
                    .count();
            compile_chunk_recursive(
                source,
                start,
                mid,
                &inner_boundaries[..mid_idx],
                start_line,
                has_use_strict,
                base_options,
                out,
            )?;
            compile_chunk_recursive(
                source,
                mid,
                end,
                &inner_boundaries[mid_idx + 1..],
                mid_line,
                has_use_strict,
                base_options,
                out,
            )?;
            Ok(())
        }
        Err(err) => Err(err),
    }
}

/// Split and compile classic script source after a whole-module attempt already hit a pool
/// overflow error, avoiding a redundant full-file compilation pass.
pub fn compile_script_chunks_after_overflow(
    source: &str,
    options: &CompileOptions,
    original_err: CompileError,
) -> Result<Vec<Vec<u8>>, CompileError> {
    if !options.is_script || options.return_module_namespace {
        return Err(original_err);
    }
    let Some(plan) = analyze_script_splits(source, &options.filename, options.is_typescript) else {
        return Err(original_err);
    };
    if plan.boundaries.is_empty() {
        return Err(original_err);
    }
    let mut chunk_base_options = options.clone();
    if chunk_base_options.source_map.is_none()
        && chunk_base_options.line_offset == 0
        && let Some(inline_json) = SourceMapV3::extract_inline_json(source)
    {
        chunk_base_options.source_map = Some(inline_json);
    }
    let ranges = split_ranges_from_boundaries(source.len(), &plan.boundaries, DEFAULT_CHUNK_BYTES)
        .unwrap_or_else(|| {
            let mid = plan.boundaries[plan.boundaries.len() / 2];
            vec![(0, mid), (mid, source.len())]
        });
    let mut out = Vec::with_capacity(ranges.len());
    let mut cursor_byte = 0usize;
    let mut cursor_line = 0usize;
    for (start, end) in ranges {
        cursor_line += source[cursor_byte..start]
            .bytes()
            .filter(|&b| b == b'\n')
            .count();
        cursor_byte = start;
        let b_lo = plan.boundaries.partition_point(|&off| off <= start);
        let b_hi = plan.boundaries.partition_point(|&off| off < end);
        compile_chunk_recursive(
            source,
            start,
            end,
            &plan.boundaries[b_lo..b_hi],
            cursor_line,
            plan.has_use_strict,
            &chunk_base_options,
            &mut out,
        )?;
    }
    Ok(out)
}

/// Compile classic script source into one or more `.ibc` modules, splitting along top-level
/// Metro `__d(...)` boundaries if a single module exceeds the function/pool limit.
pub fn compile_script_chunks(
    source: &str,
    options: &CompileOptions,
) -> Result<Vec<Vec<u8>>, CompileError> {
    match compile_source(source, options) {
        Ok(ibc) => Ok(vec![ibc]),
        Err(err)
            if options.is_script
                && !options.return_module_namespace
                && is_pool_overflow_error(&err) =>
        {
            compile_script_chunks_after_overflow(source, options, err)
        }
        Err(err) => Err(err),
    }
}

/// Pack chunks from [`compile_script_chunks_after_overflow`] into a single `.ibc` module or
/// an `IBXB` v1 container.
pub fn compile_script_bundle_after_overflow(
    source: &str,
    options: &CompileOptions,
    original_err: CompileError,
) -> Result<Vec<u8>, CompileError> {
    let chunks = compile_script_chunks_after_overflow(source, options, original_err)?;
    if chunks.len() == 1 {
        Ok(chunks.into_iter().next().unwrap())
    } else {
        encode_ibxb(&chunks).map_err(|e| CompileError::new(e.to_string()))
    }
}

/// Compile classic script source into either a single `.ibc` (`IBC0`) module or an `IBXB` v1
/// multi-chunk container when the script exceeds the per-module function/pool limit.
pub fn compile_script_bundle(
    source: &str,
    options: &CompileOptions,
) -> Result<Vec<u8>, CompileError> {
    let chunks = compile_script_chunks(source, options)?;
    if chunks.len() == 1 {
        Ok(chunks.into_iter().next().unwrap())
    } else {
        encode_ibxb(&chunks).map_err(|e| CompileError::new(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CompileLimits, ScriptOrigin, compile_dynamic_function, compile_vm_script};
    use ibex_bc::format::IBC_MAGIC;
    use ibex_vm::{Vm, VmConfig, modules_rt::RuntimeProfile};

    fn global_str(vm: &mut Vm, name: &str) -> String {
        let v = vm.get_global(name);
        vm.format_value(v)
    }

    #[test]
    fn split_handles_tail_flush_and_single_boundary() {
        let src = "var __r = 0;\n__d(function(){return 1;},0,[]);\n__d(function(){return 2;},1,[]);\n__d(function(){return 3;},2,[]);\n__r(0);\n";
        let parts = split_metro_bundle_chunks(src, 40).expect("should split");
        assert!(parts.len() >= 2);
        assert_eq!(parts.concat(), src);

        let tail_src = format!(
            "var p = 0;\n__d(function(){{}},0,[]);\n__d(function(){{return \"{}\";}},1,[]);\n",
            "x".repeat(120)
        );
        let tail_parts = split_metro_bundle_chunks(&tail_src, 60).expect("tail flush must split");
        assert_eq!(tail_parts.len(), 2);
        assert_eq!(tail_parts.concat(), tail_src);
        assert!(tail_parts[0].len() <= 60);

        let single_src = format!(
            "__d(function(){{return \"{}\";}},0,[]);\n__d(function(){{return \"{}\";}},1,[]);\n",
            "a".repeat(50),
            "b".repeat(50)
        );
        let single_parts =
            split_metro_bundle_chunks(&single_src, 80).expect("single boundary must split");
        assert_eq!(single_parts.len(), 2);
        assert_eq!(single_parts.concat(), single_src);
    }

    #[test]
    fn compile_script_bundle_single_chunk_passthrough_is_ibc0() {
        let src = "var x = 1;\n__d(function(){return x;},0,[]);\n";
        let opts = CompileOptions {
            is_script: true,
            filename: "small.js".into(),
            ..Default::default()
        };
        let bytes = compile_script_bundle(src, &opts).expect("compile");
        assert_eq!(&bytes[..4], &IBC_MAGIC);
        ibex_bc::verify_module_header(&bytes).expect("valid single IBC0");
    }

    #[test]
    fn compile_script_bundle_overflow_bisects_and_matches_whole_execution() {
        let src = concat!(
            "\"use strict\";\n",
            "const BASE = 40;\n",
            "let acc = 0;\n",
            "class Adder { constructor(v) { this.v = v; } }\n",
            "var mods = {};\n",
            "function __d(f, id) { mods[id] = f; }\n",
            "__d(function() { acc += new Adder(BASE).v; }, 0, []);\n",
            "__d(function() { acc += 2; return typeof this; }, 1, []);\n",
            "__d(function() { return acc; }, 2, []);\n",
            "__d(function() { throw new Error('boom-here'); }, 3, []);\n",
            "mods[0]();\n",
            "const f1 = mods[1];\n",
            "const strictThis = f1();\n",
            "let errStack = '';\n",
            "try { mods[3](); } catch (e) { errStack = String(e.stack); }\n",
            "globalThis.__res = [mods[2](), strictThis, errStack];\n",
        );

        let whole_opts = CompileOptions {
            is_script: true,
            filename: "bundle.js".into(),
            ..Default::default()
        };
        let whole_ibc = compile_source(src, &whole_opts).expect("whole compile");
        let mut vm_whole = Vm::new(VmConfig::default()).unwrap();
        vm_whole.run_module(whole_ibc).expect("whole run");
        let whole_out = global_str(&mut vm_whole, "__res");

        let split_opts = CompileOptions {
            is_script: true,
            shared_script_realm: false,
            filename: "bundle.js".into(),
            limits: CompileLimits {
                max_functions: 3,
                ..CompileLimits::default()
            },
            ..Default::default()
        };
        let ibxb = compile_script_bundle(src, &split_opts).expect("split compile");
        assert_eq!(&ibxb[..4], &IBXB_MAGIC);
        let chunks = decode_ibxb(&ibxb).expect("decode IBXB");
        assert!(chunks.len() >= 3, "expected recursive bisection into >=3 chunks");

        let mut vm_split = Vm::new(VmConfig::default()).unwrap();
        vm_split.run_bundle(&ibxb).expect("bundle run");
        let split_out = global_str(&mut vm_split, "__res");

        assert_eq!(split_out, whole_out);
        assert!(split_out.contains("42,undefined,"), "unexpected output: {split_out}");
        assert!(
            split_out.contains("bundle.js:10:"),
            "expected original filename & line 10 in stack, got: {split_out}"
        );
    }

    #[test]
    fn compile_script_bundle_ignores_fake_boundaries_in_literals_comments_and_nested_blocks() {
        let src = concat!(
            "var mods = {};\n",
            "function __d(f, id) { mods[id] = f; }\n",
            "const tpl = `\n__d(function(){return 99;},99,[]);\n`;\n",
            "/*\n__d(function(){return 98;},98,[]);\n*/\n",
            "const cont = \"a\\\n__d(function(){return 97;},97,[])\";\n",
            "function nested() {\n__d(function(){return 96;},96,[]);\n}\n",
            "__d(function() { return tpl.length + cont.length; }, 0, []);\n",
            "__d(function() { return 2; }, 1, []);\n",
            "__d(function() { return 3; }, 2, []);\n",
            "globalThis.__ok = mods[0]() > 0 && mods[1]() + mods[2]() === 5;\n",
        );
        let opts = CompileOptions {
            is_script: true,
            filename: "tricky.js".into(),
            limits: CompileLimits {
                max_functions: 4,
                ..CompileLimits::default()
            },
            ..Default::default()
        };
        let ibxb = compile_script_bundle(src, &opts).expect("must ignore fake __d( occurrences");
        assert_eq!(&ibxb[..4], &IBXB_MAGIC);
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        vm.run_bundle(&ibxb).expect("run tricky bundle");
        assert_eq!(global_str(&mut vm, "__ok"), "true");
    }

    #[test]
    fn compile_script_bundle_refuses_hoisted_var_block_fn_and_relative_dynamic_import() {
        let limits = CompileLimits {
            max_functions: 3,
            ..CompileLimits::default()
        };
        let opts = CompileOptions {
            is_script: true,
            filename: "hoist.js".into(),
            limits,
            ..Default::default()
        };
        let cases = [
            // Direct top-level FunctionDeclaration after __d(...)
            concat!(
                "var mods = {};\n",
                "function __d(f, id) { mods[id] = f; }\n",
                "__d(function() { return 1; }, 0, []);\n",
                "__d(function() { return 2; }, 1, []);\n",
                "__d(function() { return 3; }, 2, []);\n",
                "function tailFn() { return 7; }\n",
            ),
            // Top-level var after __d(...)
            concat!(
                "var mods = {};\n",
                "function __d(f, id) { mods[id] = f; }\n",
                "__d(function() { return 1; }, 0, []);\n",
                "__d(function() { return 2; }, 1, []);\n",
                "__d(function() { return 3; }, 2, []);\n",
                "var late = 5;\n",
            ),
            // Nested var inside if/block/for after __d(...)
            concat!(
                "var mods = {};\n",
                "function __d(f, id) { mods[id] = f; }\n",
                "__d(function() { return 1; }, 0, []);\n",
                "__d(function() { return 2; }, 1, []);\n",
                "__d(function() { return 3; }, 2, []);\n",
                "if (true) { for (var k = 0; k < 1; k++) {} }\n",
            ),
            // Block-nested sloppy FunctionDeclaration after __d(...)
            concat!(
                "var mods = {};\n",
                "function __d(f, id) { mods[id] = f; }\n",
                "__d(function() { return 1; }, 0, []);\n",
                "__d(function() { return 2; }, 1, []);\n",
                "__d(function() { return 3; }, 2, []);\n",
                "{ function bf() { return 1; } }\n",
            ),
            // Literal relative import('./...') that would be silently dropped without compile_file
            concat!(
                "var mods = {};\n",
                "function __d(f, id) { mods[id] = f; }\n",
                "__d(function() { return import('./dep.js'); }, 0, []);\n",
                "__d(function() { return 2; }, 1, []);\n",
                "__d(function() { return 3; }, 2, []);\n",
            ),
        ];
        for (i, src) in cases.iter().enumerate() {
            let err = compile_script_bundle(src, &opts)
                .expect_err(&format!("case {i} must refuse splitting"));
            assert!(is_pool_overflow_error(&err), "case {i} unexpected err: {err}");
        }
    }

    #[test]
    fn compile_script_bundle_rejects_non_script_return_namespace_and_unsplittable() {
        let src = "var mods = {};\nfunction __d(f,id){mods[id]=f;}\n__d(function(){},0,[]);\n__d(function(){},1,[]);\n__d(function(){},2,[]);\n";
        let limits = CompileLimits {
            max_functions: 2,
            ..CompileLimits::default()
        };

        let non_script = CompileOptions {
            is_script: false,
            limits: limits.clone(),
            ..Default::default()
        };
        assert!(compile_script_bundle(src, &non_script).is_err());

        let ns_opts = CompileOptions {
            is_script: true,
            return_module_namespace: true,
            limits: limits.clone(),
            ..Default::default()
        };
        assert!(compile_script_bundle(src, &ns_opts).is_err());

        let unsplittable = "function a(){} function b(){} function c(){}";
        let script_opts = CompileOptions {
            is_script: true,
            limits,
            ..Default::default()
        };
        assert!(compile_script_bundle(unsplittable, &script_opts).is_err());
    }

    #[test]
    fn compile_script_bundle_preserves_ts_extension_and_explicit_and_inline_source_maps() {
        let sm_json = r#"{"version":3,"sources":["orig.ts"],"mappings":";;;yBAuCA"}"#;
        let src_base = concat!(
            "var mods: Record<number, () => number> = {};\n",
            "function __d(f: () => number, id: number): void { mods[id] = f; }\n",
            "__d(function(): number { return 1; }, 0);\n",
            "__d(function(): number { throw new Error('mapped'); }, 1);\n",
            "__d(function(): number { return 3; }, 2);\n",
            "try { mods[1](); } catch (e: any) { globalThis.__stack = String(e.stack); }\n",
        );

        // 1. Explicit options.source_map
        let opts = CompileOptions {
            is_script: true,
            is_typescript: false,
            filename: "metro.ts".into(),
            source_map: Some(sm_json.to_owned()),
            limits: CompileLimits {
                max_functions: 3,
                ..CompileLimits::default()
            },
            ..Default::default()
        };
        let ibxb = compile_script_bundle(src_base, &opts).expect("compile ts script bundle");
        assert_eq!(&ibxb[..4], &IBXB_MAGIC);
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        vm.run_bundle(&ibxb).expect("run ts bundle");
        let stack = global_str(&mut vm, "__stack");
        assert!(
            stack.contains("orig.ts:40:"),
            "expected source-mapped orig.ts:40 in chunk stack, got: {stack}"
        );

        // 2. Inline //# sourceMappingURL=data:application/json,...
        let inline_src = format!(
            "{src_base}//# sourceMappingURL=data:application/json,{}\n",
            sm_json.replace('"', "%22").replace('{', "%7B").replace('}', "%7D")
        );
        let inline_opts = CompileOptions {
            is_script: true,
            is_typescript: false,
            filename: "metro.ts".into(),
            source_map: None,
            limits: CompileLimits {
                max_functions: 3,
                ..CompileLimits::default()
            },
            ..Default::default()
        };
        let inline_ibxb =
            compile_script_bundle(&inline_src, &inline_opts).expect("compile inline map bundle");
        assert_eq!(&inline_ibxb[..4], &IBXB_MAGIC);
        let mut vm2 = Vm::new(VmConfig::default()).unwrap();
        vm2.run_bundle(&inline_ibxb).expect("run inline map bundle");
        let stack2 = global_str(&mut vm2, "__stack");
        assert!(
            stack2.contains("orig.ts:40:"),
            "expected inline source-mapped orig.ts:40 in chunk stack, got: {stack2}"
        );
    }

    #[test]
    fn dynamic_function_and_vm_script_do_not_infer_ts_or_jsx_from_filename() {
        // Valid JS comparison `a<b>c` must not fail as JSX when caller filename ends in `.tsx`.
        compile_dynamic_function("a, b, c", "return a<b>c;", false, false, Some(("caller.tsx", "__load")))
            .expect("dynamic Function from .tsx caller must parse as JS");
        // TypeScript syntax must still be rejected by `new Function` and `vm.Script` even with `.ts`.
        assert!(
            compile_dynamic_function("a: number", "return a as any;", false, false, Some(("caller.ts", "__load")))
                .is_err()
        );
        let mut origin = ScriptOrigin::default();
        assert!(compile_vm_script("const x: number = 1;", "x.ts", &mut origin).is_err());
        let mut jsx_origin = ScriptOrigin::default();
        compile_vm_script("var a = 1, b = 2, c = 0; a<b>c;", "x.tsx", &mut jsx_origin)
            .expect("vm.Script with .tsx filename must parse as JS");
    }

    #[test]
    fn run_bundle_executes_in_order_stops_on_throw_defers_microtasks_and_enforces_upfront_admission() {
        let opts = CompileOptions::classic_script();
        // 1. Order + deferred microtask checkpoint (runs only after final chunk).
        let c0 = compile_source(
            "globalThis.__log = ['c0']; Promise.resolve().then(() => globalThis.__log.push('micro'));",
            &opts,
        )
        .unwrap();
        let c1 = compile_source("globalThis.__log.push('c1'); 123;", &opts).unwrap();
        let ok_bundle = encode_ibxb(&[c0, c1]).unwrap();
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        let ret = vm.run_bundle(&ok_bundle).expect("run ok bundle");
        assert_eq!(vm.format_value(ret), "123");
        assert_eq!(global_str(&mut vm, "__log"), "c0,c1,micro");

        // 2. Stops at the first throwing chunk without running subsequent chunks.
        let t0 = compile_source("globalThis.__ran = ['t0'];", &opts).unwrap();
        let t1 = compile_source("globalThis.__ran.push('t1'); throw new Error('stop');", &opts)
            .unwrap();
        let t2 = compile_source("globalThis.__ran.push('t2');", &opts).unwrap();
        let throw_bundle = encode_ibxb(&[t0, t1, t2]).unwrap();
        let mut vm2 = Vm::new(VmConfig::default()).unwrap();
        let err = vm2.run_bundle(&throw_bundle).expect_err("must stop on throw");
        assert!(err.to_string().contains("stop"), "unexpected err: {err}");
        assert_eq!(global_str(&mut vm2, "__ran"), "t0,t1");

        // 3. Corrupt later chunk fails verification before executing chunk 0.
        let good0 = compile_source("globalThis.__sideEffect = true;", &opts).unwrap();
        let bad1 = b"NOT_IBC".to_vec();
        let bad_bundle = encode_ibxb(&[good0.clone(), bad1]).unwrap();
        let mut vm3 = Vm::new(VmConfig::default()).unwrap();
        assert!(vm3.run_bundle(&bad_bundle).is_err());
        assert_eq!(global_str(&mut vm3, "__sideEffect"), "undefined");

        // 4. Denied Gate 1 runtime profile on chunk 1 rejects the bundle before executing chunk 0.
        let mut req_opts = opts.clone();
        req_opts.required_profiles = ibex_bc::PROFILE_FETCH;
        let gated1 = compile_source("globalThis.__gated = true;", &req_opts).unwrap();
        let gated_bundle = encode_ibxb(&[good0, gated1]).unwrap();
        let mut vm4 = Vm::new(VmConfig::default()).unwrap();
        vm4.set_runtime_profile(RuntimeProfile::CORE);
        let err = vm4
            .run_bundle(&gated_bundle)
            .expect_err("missing profile on chunk 1 must fail before chunk 0 executes");
        assert!(err.to_string().contains("profile"), "unexpected err: {err}");
        assert_eq!(global_str(&mut vm4, "__sideEffect"), "undefined");
    }
}
