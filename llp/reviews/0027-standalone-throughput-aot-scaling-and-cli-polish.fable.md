# Panel Review — LLP 0027 (Seat 2: Fable xhigh)

- **Document:** `llp/0027-standalone-throughput-aot-scaling-and-cli-polish.rfc.md`
- **Reviewer:** `claude --model fable --effort xhigh`
- **Date:** 2026-12-09

**Verdict:** the RFC has fundamental problems in B, E and F3, and a wrong premise in C. A and C are worth doing, in that order, before anything else is measured. I read source only; nothing was built or run, and I did not see the bytecode of the named hot functions.

## Fundamental issues

1. **B and E are built on a wrong diagnosis: the "missing" string fast paths already exist.**
   - **Issue:** `ibex_try_call_native_fast` already has C paths for `indexOf`/`includes`, `charCodeAt`, `startsWith`/`endsWith` and `slice` (`dispatch_native.c:48,77,357,373,433`), and `Set.has` is in `dispatch_coll.c:21`. The interpreter already inlines `charCodeAt` (`dispatch_shared.inc.c:842`).
   - **Why it matters:** B2/E would add a second copy one layer up, saving a call and an if-chain rather than a slow path. The 27,202 `endsWith` misses mean a guard in the existing path fails (`dispatch_native.c:357-366`: both strings one-byte, `str_raw_view` succeeds). That points at the receiver's representation, which would defeat every string op on `raw`.
   - **Instead:** root-cause `endsWith` first. Put any new inline path in one shared helper used by both interpreter and AOT.

2. **B1 and B4 as written will not change the outcome for the cited functions.**
   - **B1:** `use_ool_helpers` at `emit.rs:212` carries the same `num_functions > 96 && code_len > 128` clause. It is what disables `ibex_aot_call_leaf_N` (`emit_call.rs:87`), so B2's AOT half is unreachable unless that line changes too. `emit.rs:208` and `:271` are also module-size gates.
   - **B1, per-function gates:** `label_pcs > 24`, `call_count >= 5` and `code_len > 512` will likely keep a branchy scanner like `highlightCodeLine` compact regardless (inferred).
   - **B4:** constructors are already excluded in large modules (`select.rs:271`), so `GitIgnoreMatcher` was selected for another reason.
   - **Instead:** dump the AOT report for the four named functions and see which gates fire. For ranking, use the existing `.cpuprofile` selection path (`select.rs:652`) rather than heuristics that name benchmark functions.

3. **A changes the baseline that B and E were measured on, and E's target has no cost model.**
   - **Issue:** the string fast paths live in the helper TUs built at `-Os`, and their slow paths in Rust at `-Oz`. The RFC does not say which profile produced the 91–110 ms `S2a` figure.
   - **Why it matters:** JS AOT loses to the interpreter in all three measurements cited (497 vs 364 ms, 57.6 vs 44.3 ms, and S3 in LLP 0025). The 4.6–5.6× gaps on `tAsmOverhead`/`tMd` are ordinary interpreter-vs-JIT ratios; trimming call overhead will not halve them.
   - **Instead:** land A, re-profile, then decide. Give B an exit criterion (selected AOT ≥ interpreter on `S2a`) or leave leaves-only as the default.

4. **A is the right fix but blunter than stated.**
   - **Coupling:** `build.rs:92-93` keys on `OPT_LEVEL`. A per-package `opt-level = 3` should flip `is_size_profile` off and put all helper TUs at `-O3` automatically (my reading of Cargo, not run), so the two bullets are not independent.
   - **Blast radius:** the override applies to everything built with `release-size`, including `libibex_aot_rt.a` for `ibex3c --aot-size` (`build-standalone-stubs.sh:47`), whose purpose is size.
   - **Size estimate:** +150–300 KiB is a guess for whole-crate `-O3` on a crate that is mostly cold builtins.
   - **Instead:** use a separate stub profile or accept the `--aot-size` growth explicitly. Measure `s`/`2`/`3` on the Rust side and set a size ceiling up front.

5. **C's premise is wrong, and F3 puts Segmenter where its users cannot reach it.**
   - **C:** the script builds the generic lib with default features `web-fetch,zlib,crypto` (`ibex-standalone-aot-rt/Cargo.toml:12`), not all features. The shipped lib therefore fails closed for `--aot --profile net|sqlite` (`ibex-standalone-aot-rt/src/lib.rs:137-145`). The 7.4–7.9 MiB figure came from a lib the script does not produce. C is a correctness fix; re-measure the saving.
   - **F3:** `ibex-standalone` does not enable `ibex-vm/intl` (only `ibex-cli` does), and stub profiles are a linear chain. Segmenter in `ibex-intl` is either unreachable for `string-width`-style packages or needs a new profile axis that doubles C's matrix. `icu_segmenter` is in `Cargo.lock` only via `textwrap`, which says nothing about its size cost.

## Workstream verdicts

| Workstream | Verdict | Scope |
|---|---|---|
| A | DO, first | Own profile or explicit `--aot-size` trade; size ceiling |
| B | SCOPE DOWN | Do B3. B1 only after the gate report, including `emit.rs:212`. Fold B2 into E. Skip B4 |
| C | DO | Treat as a correctness fix; re-measure size |
| D | D1 SKIP, D2 SCOPE DOWN | See answers below |
| E | SCOPE DOWN | `endsWith` root cause only until re-baselined after A |
| F | F1 DO, F2 and F3 SCOPE DOWN | See answers below |

## Open questions

- **D1 (static scan vs lazy getters):** skip it.
  - Source scanning is too fragile; a false negative is a runtime failure inside a dependency.
  - Lazy getters fire on any `typeof fetch` probe, which the SDKs in §1 are likely to trigger at import (not verified). They would also have to install after `lockdown_web_core` (`host/mod.rs:683`).
  - The RFC gives no measured cost for the eager init, and `--no-web` exists.
  - If a measurement later justifies it, check the compiled `.ibc` atom table at build time, where false positives are harmless.

- **D2 (does `Module` retain the bytes):** yes.
  - `Module.bytes` is an `Arc<[u8]>` (`modules_rt.rs:171`) built by a copy at `:290`; `ModuleView` borrows it. The whole uncompressed `.ibc` is private memory per process.
  - The saving is capped at the `.ibc` size, which the RFC does not state. LLP 0026 Finding B attributes the per-tab footprint to nursery and malloc. Measure first.
  - If it is worth it, back modules with `&'static [u8]`. The AOT path already receives a pointer into the binary's read-only data and copies it (`ibex-standalone-aot-rt/src/lib.rs:114`), so that fixes the recommended packaging mode with no mmap and no gzip trade-off.

- **F2 (`normalize`):** neither (a) nor `intl`-gated (b).
  - (a) breaks the §3 non-goal: a `String.prototype` method is always reachable, so its tables cannot be stripped.
  - Gating on `intl` hides it from standalone.
  - Have core validate the form and return ASCII input unchanged. Route non-ASCII through a hook that `ibex-standalone` installs, and throw clearly when the hook is absent.
  - Neither normalization crate is in `Cargo.lock` today, so this is a new dependency either way.

- **F3 (`Intl.Segmenter` default):** ship grapheme-only, default-on in the standalone host, and leave word/sentence to an `intl` build. Recent `string-width` constructs a Segmenter at import (from memory, not checked here). Measure the grapheme-only size before trusting the 300–500 KiB estimate.
