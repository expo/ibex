//! Sound static `.ibc` subsystem reachability analysis for link-time dead-stripping (`--aot-size`).
//!
//! Scans the `.ibc` string pool, function flags, and opcodes to determine which optional ES2024
//! subsystems (`JSON`, `Date`, `RegExp`, `TypedArray`/`DataView`, `Collections`, `Promise`,
//! `URI/structuredClone`) the module can reach. Whenever dynamic reflection (`globalThis`, `eval`,
//! `Function`, `Reflect`, `Proxy`, `structuredClone`) is present, conservatively enables **all**
//! subsystems so ES2024 semantics are never violated. `globalThis` itself only counts once its
//! value leaves fixed-name accesses.

use ibex_bc::format::{ExceptionHandler, ModuleView};
use ibex_bc::liveness::{op_normal_succs, op_use_def};
use ibex_bc::{DecodedInst, DecodedOp, FUNC_FLAG_ASYNC, decode_all};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct RequiredSubsystems {
    pub json: bool,
    pub date: bool,
    pub regexp: bool,
    pub typed_array: bool,
    pub collections: bool,
    pub promise: bool,
    pub uri_clone: bool,
    pub iterator_helpers: bool,
}

impl RequiredSubsystems {
    pub const fn all() -> Self {
        Self {
            json: true,
            date: true,
            regexp: true,
            typed_array: true,
            collections: true,
            promise: true,
            uri_clone: true,
            iterator_helpers: true,
        }
    }

    pub const fn none() -> Self {
        Self {
            json: false,
            date: false,
            regexp: false,
            typed_array: false,
            collections: false,
            promise: false,
            uri_clone: false,
            iterator_helpers: false,
        }
    }
}

const DYNAMIC_ESCAPE_STRINGS: &[&str] = &[
    "globalThis",
    "eval",
    "Function",
    "Reflect",
    "Proxy",
    "structuredClone",
];

const REGEXP_TRIGGER_STRINGS: &[&str] = &[
    "RegExp",
    "match",
    "matchAll",
    "search",
    "replace",
    "replaceAll",
    "split",
];

const TYPED_ARRAY_TRIGGER_STRINGS: &[&str] = &[
    "ArrayBuffer",
    "SharedArrayBuffer",
    "DataView",
    "TypedArray",
    "Int8Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "Int16Array",
    "Uint16Array",
    "Int32Array",
    "Uint32Array",
    "Float16Array",
    "Float16Array",
    "Float32Array",
    "Float64Array",
    "BigInt64Array",
    "BigUint64Array",
];

const COLLECTIONS_TRIGGER_STRINGS: &[&str] = &[
    "Map",
    "Set",
    "WeakMap",
    "WeakSet",
    "WeakRef",
    "FinalizationRegistry",
];

const PROMISE_TRIGGER_STRINGS: &[&str] = &["Promise", "queueMicrotask"];

const URI_CLONE_TRIGGER_STRINGS: &[&str] = &[
    "encodeURI",
    "decodeURI",
    "encodeURIComponent",
    "decodeURIComponent",
    "structuredClone",
];

/// Sound trigger strings for ES2025 `Iterator` & `%IteratorPrototype%` helpers (`LLP 0034` §2.1).
/// Covers all 11 helper names plus `Iterator` and `from` so no trimmed build can miss a reachable helper.
///
/// @ref LLP 0034#21-link-by-use-placement-subsystemhooks----aot-size-trimming--exact-vm-wiring — sound IteratorHelpers trim triggers
const ITERATOR_HELPERS_TRIGGER_STRINGS: &[&str] = &[
    "Iterator",
    "from",
    "map",
    "filter",
    "take",
    "drop",
    "flatMap",
    "reduce",
    "toArray",
    "forEach",
    "some",
    "every",
    "find",
];

/// Whether the `globalThis` loaded into `reg` by `insts[start]` can go anywhere but a read, write
/// or test under a fixed name. Those names are in the string pool, which the caller has already
/// scanned. A call receiver, stored value, capture or computed key can hand the object to code
/// that builds a name at run time, in any function of the module.
fn global_escapes(
    insts: &[DecodedInst],
    handlers: &[ExceptionHandler],
    pcs: &BTreeMap<usize, usize>,
    num_regs: u16,
    start: usize,
    reg: u8,
) -> bool {
    let fixed_key = |at: usize, key: u8| {
        insts[at.saturating_sub(2)..at]
            .iter()
            .rev()
            .find(|i| op_use_def(i.op, num_regs).1.contains(key))
            .is_some_and(|i| matches!(i.op, DecodedOp::LoadStr { .. }))
    };
    let mut seen = BTreeSet::new();
    let mut work = vec![(start + 1, reg)];
    while let Some((at, r)) = work.pop() {
        if at >= insts.len() || !seen.insert((at, r)) {
            continue;
        }
        let op = insts[at].op;
        let (uses, defs) = op_use_def(op, num_regs);
        if uses.contains(r) {
            match op {
                DecodedOp::GetById { .. } | DecodedOp::TypeOf { .. } => {}
                DecodedOp::PutById { val, .. } if val != r => {}
                DecodedOp::In { key, obj, .. } if obj == r && key != r && fixed_key(at, key) => {}
                DecodedOp::Mov { dst, .. } if dst != r => {
                    work.extend(
                        op_normal_succs(op, at, insts.len(), pcs)
                            .into_iter()
                            .flatten()
                            .map(|s| (s, dst)),
                    );
                }
                _ => return true,
            }
        }
        // A handler still sees the value the instruction would have overwritten.
        for h in handlers {
            if (h.try_start as usize..h.try_end as usize).contains(&insts[at].pc)
                && h.exc_reg != u16::from(r)
                && let Some(&to) = pcs.get(&(h.handler_pc as usize))
            {
                work.push((to, r));
            }
        }
        if !defs.contains(r) {
            work.extend(
                op_normal_succs(op, at, insts.len(), pcs)
                    .into_iter()
                    .flatten()
                    .map(|s| (s, r)),
            );
        }
    }
    false
}

/// Conservatively compute which optional ES2024 subsystems an `.ibc` module can reach.
pub fn analyze_required_subsystems(view: &ModuleView<'_>) -> RequiredSubsystems {
    let mut req = RequiredSubsystems::none();

    for sid in 0..view.header.num_strings {
        let Some(entry) = view.string_entry(sid) else {
            continue;
        };
        if entry.is_two_byte {
            continue;
        }
        let Ok(s) = core::str::from_utf8(entry.raw) else {
            continue;
        };
        if DYNAMIC_ESCAPE_STRINGS.contains(&s) {
            return RequiredSubsystems::all();
        }
        if s == "JSON" {
            req.json = true;
        }
        if s == "Date" {
            req.date = true;
        }
        if REGEXP_TRIGGER_STRINGS.contains(&s) {
            req.regexp = true;
        }
        if TYPED_ARRAY_TRIGGER_STRINGS.contains(&s) {
            req.typed_array = true;
        }
        if COLLECTIONS_TRIGGER_STRINGS.contains(&s) {
            req.collections = true;
        }
        if PROMISE_TRIGGER_STRINGS.contains(&s) {
            req.promise = true;
        }
        if URI_CLONE_TRIGGER_STRINGS.contains(&s) {
            req.uri_clone = true;
        }
        if ITERATOR_HELPERS_TRIGGER_STRINGS.contains(&s) {
            req.iterator_helpers = true;
        }
    }

    // Scan function flags & decoded opcodes for async functions and compiler-emitted builtins.
    for fid in 0..view.header.num_functions {
        let Some(meta) = view.function_meta(fid) else {
            return RequiredSubsystems::all();
        };
        if (meta.flags & FUNC_FLAG_ASYNC) != 0 {
            req.promise = true;
        }
        let Some(code) = view.function_code(&meta) else {
            return RequiredSubsystems::all();
        };
        let Ok(insts) = decode_all(code) else {
            return RequiredSubsystems::all();
        };
        let Some(handlers) = view.function_handlers(fid) else {
            return RequiredSubsystems::all();
        };
        let pcs: BTreeMap<_, _> = insts
            .iter()
            .enumerate()
            .map(|(i, inst)| (inst.pc, i))
            .collect();
        let mut has_this = false;
        let mut has_dynamic_lookup = false;
        for (i, inst) in insts.iter().enumerate() {
            match inst.op {
                DecodedOp::LoadGlobal(r) => {
                    if global_escapes(&insts, &handlers, &pcs, meta.num_regs, i, r) {
                        return RequiredSubsystems::all();
                    }
                }
                DecodedOp::LoadThis(_) => {
                    has_this = true;
                }
                DecodedOp::GetByVal { .. } => {
                    has_dynamic_lookup = true;
                }
                DecodedOp::GetById { atom, .. } => {
                    if view
                        .string_entry(u32::from(atom))
                        .is_some_and(|e| !e.is_two_byte && e.raw == b"constructor")
                    {
                        return RequiredSubsystems::all();
                    }
                }
                DecodedOp::CallBuiltin { bid, .. } => match bid {
                    170 | 410 => req.regexp = true,          // RegExpCtor, RegExpLitTest
                    110 => req.json = true,                  // JsonParse
                    315 => req.date = true,                  // DateCtor
                    400..=403 => req.collections = true,     // PrivateBrand* (WeakMap fallback)
                    406 => req.typed_array = true,           // InternalBytesFromHex
                    572 | 573 | 601..=603 => req.promise = true, // AwaitPromiseThen, AsyncFromSyncFulfill, AsyncGen*
                    _ => {}
                },
                _ => {}
            }
        }
        if has_this && has_dynamic_lookup {
            return RequiredSubsystems::all();
        }
    }

    req
}

#[cfg(test)]
mod tests {
    use super::*;
    use ibex_bc::{Emitter, FuncBuild, ModuleBuilder, Opcode, verify_module_header};

    fn single_fn_module(strings: &[&str], flags: u16) -> Vec<u8> {
        let mut mb = ModuleBuilder::new();
        let name = mb.intern_string("main");
        for s in strings {
            let _ = mb.intern_string(s);
        }
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 0, 42);
        e.emit_u8(Opcode::Ret, 0);
        mb.add_function(FuncBuild {
            name_str: name,
            num_params: 0,
            num_regs: 1,
            num_upvalues: 0,
            num_ics: 0,
            flags,
            code: e.finish(),
            handlers: vec![],
        });
        mb.finish()
    }

    #[test]
    fn minimal_arithmetic_module_needs_no_optional_subsystems() {
        let bytes = single_fn_module(&["console", "log"], 0);
        let view = verify_module_header(&bytes).unwrap();
        assert_eq!(analyze_required_subsystems(&view), RequiredSubsystems::none());
    }

    #[test]
    fn json_and_global_this_trigger_expected_subsystems() {
        let bytes = single_fn_module(&["JSON"], 0);
        let view = verify_module_header(&bytes).unwrap();
        let req = analyze_required_subsystems(&view);
        assert!(
            req.json
                && !req.date
                && !req.regexp
                && !req.typed_array
                && !req.collections
                && !req.promise
                && !req.uri_clone
                && !req.iterator_helpers
        );

        let bytes2 = single_fn_module(&["globalThis"], 0);
        let view2 = verify_module_header(&bytes2).unwrap();
        assert_eq!(analyze_required_subsystems(&view2), RequiredSubsystems::all());
    }

    #[test]
    fn wave3_subsystems_trigger_independently() {
        let b_map = single_fn_module(&["Map"], 0);
        let r_map = analyze_required_subsystems(&verify_module_header(&b_map).unwrap());
        assert!(r_map.collections && !r_map.promise && !r_map.uri_clone && !r_map.json);

        let b_async = single_fn_module(&[], FUNC_FLAG_ASYNC);
        let r_async = analyze_required_subsystems(&verify_module_header(&b_async).unwrap());
        assert!(r_async.promise && !r_async.collections && !r_async.uri_clone);

        let b_uri = single_fn_module(&["encodeURIComponent"], 0);
        let r_uri = analyze_required_subsystems(&verify_module_header(&b_uri).unwrap());
        assert!(r_uri.uri_clone && !r_uri.promise && !r_uri.collections && !r_uri.iterator_helpers);

        // Sound trigger check: `[1,2].values().reduce(...)` mentions `"reduce"` and must enable iterator_helpers!
        let b_ih = single_fn_module(&["values", "reduce"], 0);
        let r_ih = analyze_required_subsystems(&verify_module_header(&b_ih).unwrap());
        assert!(r_ih.iterator_helpers && !r_ih.json && !r_ih.promise);
    }

    #[test]
    fn two_module_bundle_trims_unused_subsystems() {
        use ibex_compile::{
            CompileOptions, ModuleFormat, ModuleResolver, ResolveError, ResolveRequest,
            ResolvedModule, compile_with_resolver,
        };
        use std::collections::HashMap;

        struct MemResolver(HashMap<String, String>);
        impl ModuleResolver for MemResolver {
            fn resolve(&mut self, req: ResolveRequest<'_>) -> Result<ResolvedModule, ResolveError> {
                let key = req.specifier.trim_start_matches("./").to_string();
                let source = self
                    .0
                    .get(&key)
                    .ok_or_else(|| ResolveError::new(format!("missing: {key}")))?
                    .clone();
                Ok(ResolvedModule {
                    id: key,
                    source,
                    format: ModuleFormat::Esm,
                    package_id: "app".into(),
                    side_effects: true,
                    inject_globals: Vec::new(),
                })
            }
        }

        let mut files = HashMap::new();
        files.insert("dep.mjs".to_string(), "export function add(a, b) { return a + b; }".to_string());
        files.insert(
            "entry.mjs".to_string(),
            "import { add } from './dep.mjs'; export const out = add(2, 3);".to_string(),
        );
        let mut resolver = MemResolver(files);
        let bytes = compile_with_resolver(
            "entry.mjs",
            &mut resolver,
            &CompileOptions {
                filename: "entry.mjs".into(),
                ..CompileOptions::default()
            },
        )
        .expect("compile two-module bundle");
        let view = verify_module_header(&bytes).expect("verify bundle");
        let req = analyze_required_subsystems(&view);
        assert!(
            !req.regexp && !req.date && !req.json && !req.typed_array && !req.collections,
            "two-module bundle should still trim unused subsystems: {req:?}"
        );
    }

    #[test]
    fn user_global_alias_read_before_dynamic_lookup_keeps_all_subsystems() {
        use ibex_compile::{CompileOptions, compile_source};

        let cases = [
            "globalThis.gg = globalThis; function look(k) { let g = globalThis; g = g.gg; return g[k]; } look(['Da', 'te'].join(''));",
            "globalThis.gg = globalThis; function look(g, k) { g = globalThis; g = g.gg; return g[k]; } look(0, ['Da', 'te'].join(''));",
            // The lookup need not be in the function that reads `globalThis`.
            "function set() { globalThis.gg = globalThis; } function look(k) { return gg[k]; } set(); look(['Da', 'te'].join(''));",
            "function get(k) { return (x => x[k])(globalThis); } get(['Da', 'te'].join(''));",
            "globalThis.f = function () { return this; }; const g = globalThis.f(); const look = k => g[k]; look('Da' + 'te');",
            "const g = globalThis; const look = k => g[k]; look(['Da', 'te'].join(''));",
            "let g = 1; try { g = globalThis; g.missing(); } catch { g = [g]; }",
            "const has = k => k in globalThis; has(['Da', 'te'].join(''));",
        ];
        for src in cases {
            let bytes = compile_source(src, &CompileOptions::default()).expect("compile");
            let view = verify_module_header(&bytes).expect("verify");
            assert_eq!(
                analyze_required_subsystems(&view),
                RequiredSubsystems::all(),
                "aliased globalThis property read followed by dynamic lookup must keep all subsystems: {src}"
            );
        }
    }

    #[test]
    fn fixed_global_names_keep_unused_subsystems_out() {
        use ibex_compile::{CompileOptions, compile_source};

        let cases = [
            "globalThis.answer = 3; const a = [1, 2]; let i = 1; a[i] + globalThis.answer;",
            "if (typeof globalThis.x === 'undefined') globalThis.x = [1, 2]; const at = i => globalThis.x[i]; at(1);",
            "const g = globalThis; g.x = 1; let i = 0; [4, 5][i] + g.x;",
        ];
        for src in cases {
            let bytes = compile_source(src, &CompileOptions::default()).expect("compile");
            let view = verify_module_header(&bytes).expect("verify");
            assert_eq!(
                analyze_required_subsystems(&view),
                RequiredSubsystems::none(),
                "{src}"
            );
        }
    }
}
