//! Eager whole-module Stage-2 verifier fast path (`verify_module_all`).
//!
//! Exploits three properties of verifying every function `0..num_functions` of a Stage-1
//! verified module:
//! 1. Iterating in reverse `fn_id` order (`(0..nf).rev()`) verifies inner closures before
//!    outer parents on standard DAGs, allowing parents to hit the zero-copy borrowed Pass-4
//!    fast path without cloning `DecodedFunction` or building dependency maps.
//! 2. Uses a flat `Vec`-backed dense `VerifyCache` and a reverse sequential cursor over the
//!    Stage-1-verified strictly-sorted exception directory, avoiding hash probes and O(log N)
//!    binary searches per function.
//! 3. Holds local `StructScratch` and `AnalyzeScratch` buffers across the loop, eliminating
//!    per-function TLS `RefCell` borrows and capacity trims.
//!
//! Any failure replays in canonical forward `0..nf` order so error kind and message
//! precedence remain identical to sequential `verify_function_cached`.

use super::*;
use crate::pack_meta::ExcDirCursor;
use verify_types::AnalyzeScratch;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(super) enum ReverseOutcome {
    Verified,
    CursorFallback,
    Rejected,
}

/// Eagerly Stage-2 verify every function `0..module.header.num_functions` in `module`.
///
/// Produces identical accept/reject outcomes and identical first-error precedence as calling
/// [`verify_function_cached`] for `0..module.header.num_functions`.
pub fn verify_module_all(module: &ModuleView<'_>) -> Result<(), VerifyError> {
    match verify_module_all_reverse(module) {
        ReverseOutcome::Verified => Ok(()),
        ReverseOutcome::CursorFallback => verify_module_all_forward(module),
        ReverseOutcome::Rejected => {
            let res = verify_module_all_forward(module);
            debug_assert!(
                res.is_err(),
                "verify_module_all reverse pass rejected a module that forward verification accepted"
            );
            res
        }
    }
}

pub(super) fn verify_module_all_reverse(module: &ModuleView<'_>) -> ReverseOutcome {
    let nf = module.header.num_functions;
    if nf == 0 {
        return ReverseOutcome::Verified;
    }
    let Some(mut exc_cursor) = ExcDirCursor::new(module.bytes, &module.header) else {
        return ReverseOutcome::CursorFallback;
    };
    let mut cache = VerifyCache::new_dense(nf as usize);
    let mut struct_scratch = StructScratch::default();
    let mut analyze_scratch = AnalyzeScratch::default();

    for fn_id in (0..nf).rev() {
        if cache.verified_child(fn_id) {
            if !exc_cursor.skip_desc(fn_id) {
                return ReverseOutcome::CursorFallback;
            }
            continue;
        }
        let Ok(meta) = verify_function_structure_with_exc(
            module,
            fn_id,
            &mut struct_scratch,
            Some(&mut exc_cursor),
        ) else {
            return if exc_cursor.had_order_mismatch() {
                ReverseOutcome::CursorFallback
            } else {
                ReverseOutcome::Rejected
            };
        };
        if !meta.needs_type_analysis {
            if meta.num_upvalues > 0 {
                cache.set(fn_id, UpvalDemands::default(), false);
            }
            continue;
        }
        if struct_scratch.closure_targets.is_empty() {
            let view = struct_scratch.as_view(meta, module);
            let Ok(demands) = verify_types::analyze_single_borrowed_with_scratch(
                module,
                fn_id,
                &view,
                None,
                &mut analyze_scratch,
            ) else {
                return ReverseOutcome::Rejected;
            };
            if meta.num_upvalues > 0 {
                cache.set(fn_id, demands, false);
            }
            continue;
        }
        if struct_scratch
            .closure_targets
            .iter()
            .all(|&tid| tid != fn_id && cache.get(tid).is_some())
        {
            let view = struct_scratch.as_view(meta, module);
            let Ok(demands) = verify_types::analyze_single_borrowed_with_scratch(
                module,
                fn_id,
                &view,
                Some(&cache),
                &mut analyze_scratch,
            ) else {
                return ReverseOutcome::Rejected;
            };
            if meta.num_upvalues > 0 {
                cache.set(fn_id, demands, false);
            }
            continue;
        }
        let decoded = struct_scratch.clone_decoded(meta);
        if verify_types::verify_heap_operands_with_scratch(
            module,
            fn_id,
            &decoded,
            Some(&mut cache),
            &mut analyze_scratch,
        )
        .is_err()
        {
            return ReverseOutcome::Rejected;
        }
    }
    if !exc_cursor.is_exhausted() {
        return ReverseOutcome::CursorFallback;
    }
    ReverseOutcome::Verified
}

#[cold]
fn verify_module_all_forward(module: &ModuleView<'_>) -> Result<(), VerifyError> {
    let nf = module.header.num_functions;
    let mut cache = VerifyCache::new(nf as usize);
    for fn_id in 0..nf {
        if !cache.verified_child(fn_id) {
            verify_function_cached(module, fn_id, &mut cache)?;
        }
    }
    Ok(())
}
