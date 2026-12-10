# Panel Review — LLP 0027 (Seat 4: Opus xhigh)

- **Document:** `llp/0027-standalone-throughput-aot-scaling-and-cli-polish.rfc.md`
- **Reviewer:** `claude --model opus --effort xhigh`
- **Date:** 2026-12-09

The panel should hear this: the RFC targets the right problems, but three of its six fixes go after the wrong cause. The code shows the string fast paths already exist, the 7.4 MiB AOT binaries most likely come from linking the wrong runtime library rather than from feature bloat, and the main `compact_ics` change won't apply to the hot functions the RFC names. A, the parts of B that hold up, E and F are worth doing, retargeted as below.

## Fundamental issues (most serious first)

**1. Workstream A is the right goal, but the change hits the wrong artifacts and its key mechanism is unproven.**
- **It regresses a size product.** `[profile.release-size]` also builds `libibex_aot_rt.a`, the runtime behind `ibex3c --aot-size` (LLP 0021.003, `crates/ibex-aot/src/lib.rs:474,515`). That artifact exists to be small. Overriding `ibex-vm` and `ibex-heap` to O3 at the workspace level grows it too.
- **The `build.rs` edit is redundant.** Cargo gives each package's build script that package's own opt-level as `OPT_LEVEL`. With the override, `is_size_profile` (`crates/ibex-vm/build.rs:93`) turns false and every helper compiles at -O3 automatically. `dispatch.c` is already built at -O3 under `release-size` (`build.rs:161`).
- **Fat LTO probably undercuts it.** With `lto = "fat"`, the final link-time optimization pass runs once, at the root crate's level (`ibex-standalone` = `z`). Per-crate O3 likely survives only partly. I haven't verified this, and it is exactly what a measurement would settle.
- **The 364 ms vs 548 ms comparison isn't apples to apples.** `ibex` is built with `release` and the builder/net/sqlite features; the stub is built with `release-size` and the cli features.
- **Instead:**
  - Add a separate `[profile.release-stub]` (inheriting `release-size`) used only by `build-standalone-stubs.sh`.
  - First build `ibex-stub` under `release` with identical features to confirm the whole gap comes from the profile.
  - Then measure three variants:
    - C helpers at -O3 only (the smallest change);
    - per-package O3 overrides;
    - the inverse: O3 overall, with `package."*"` at `"z"` for third-party dependencies.

**2. B2 and E assume fast paths are missing, but they already exist. The real problem is a guard that fails.**
- `ibex_try_call_native_fast` already has C paths for:
  - `charCodeAt` (`dispatch_native.c:77`);
  - `startsWith`/`endsWith` (`:357`);
  - `indexOf`/`includes` (`:373`);
  - `slice`/`substring`, including the nursery path (`:433`).
- `Set.has` has paths in `dispatch_coll.c:21` and `dispatch_fast_extra.c:53`.
- The AOT leaf fallback reaches all of these through `ibex_try_call_native_or_cap_fast` (`:1424`).
- The 27,202 `endsWith` slow-path hits mean the guard failed. The `endsWith` path requires both strings to be 1-byte, `str_raw_view` to succeed, and the search string to be ≤4096 bytes. A string built up with `+=` (a rope) or containing non-ASCII delta text falls to Rust. The likely causes are ropes or 2-byte strings.
- The interpreter's only real edge over AOT on the markdown stage is the inline `charCodeAt` at `dispatch_shared.inc.c:842`. All of these C paths also sit in the TUs that `release-size` compiles at -Os.
- **Instead:** merge B2 into E. Add miss-reason counters per builtin id (rope, 2-byte, length cap, argument tag). Fix the guards: flatten on first scan, and add a 2-byte `memcmp` variant. Copy only the inline `charCodeAt` into `ibex_aot_call_leaf_1`, and turn the long `bid` if-chain into a switch.

**3. Workstream C misreads where the 7.4 MiB comes from.**
- The single runtime library is not "all features". `ibex-standalone-aot-rt` defaults to `web-fetch`, `zlib` and `crypto`, with no net or sqlite. The cli-vs-crypto difference is just the sha/hmac/pbkdf2/hkdf crates, a few hundred KiB at most.
- Without `--aot-size`, `locate_aot_rt_lib` searches the `ibex` binary's own directory first (`helpers.rs:43-53`). That finds `target/release/libibex_standalone_aot_rt.a`, a 16.8 MiB O3 build that exists in the tree right now. `target/release-size/` has no runtime library at all.
- `target/release/ibex-stub` is 6.9 MiB against 2.1 MiB for `release-size`, which matches the gap.
- **Instead:** re-measure with `--aot-rt target/release-size/…`, and make distributable `--aot` and `--aot-leaves-only` builds prefer the size-built runtime (or the A profile). Per-profile libraries are fine to add, but expect a small gain.

**4. B1 won't change the functions it's aimed at.**
- `compact_ics` (`emit.rs:269`) is also triggered by:
  - more than 24 labels;
  - code longer than 2048;
  - `!has_loops && num_functions > 32`, a second module-size gate the RFC misses.
- `compact_calls` is triggered by 5 or more calls, or code longer than 512.
- Branchy tokenizers like `highlightCodeLine` and `parseInlineMarkdown` will hit those regardless of `num_functions`.
- **Instead:** first print the reason behind each compact decision for the selected set, then retune with that evidence.
- B4's name-based up-ranking fits the code to this one benchmark. `select.rs` already supports profile weights via `--aot-feedback`. Fix the static `auto` mode with generic signals only: penalize code without loops and code that runs once (constructors, top-level). Up-rank nothing by name.

**5. D has no "before" numbers, and the RFC's own §3 rule says it can't proceed without them.** Answers to the open questions are below.

## Verdicts

| WS | Verdict |
|---|---|
| **A** | **Do, scoped:** separate stub profile, drop the `build.rs` edit, run the three-way measurement first. |
| **B** | **Scope down.** Fold B2 into E. B1 only after the decision-reason dump. B3: make bare `--aot` always selective with an `--aot-all` opt-in, with no cliff at 256 functions. B4: use generic signals and feedback, not names. |
| **C** | **Scope down:** fix runtime-library lookup preference first; per-profile libraries are optional. |
| **D** | **D1:** measure first, and use lazy installation only if it matters. **D2: skip.** |
| **E** | **Do,** retargeted at guard misses (rope, 2-byte, caps) plus the merged B2 work. |
| **F** | **F1 do. F2 feature-gated. F3 scope down to graphemes.** |

## Open questions

**D1 (static scan vs lazy install):** Don't scan statically. npm SDKs feature-detect (`typeof ReadableStream`, `globalThis[name]`, polyfill shims), so a missed global becomes a `ReferenceError` that only shows up on some code paths. If `--no-web` shows a material boot cost, install the web-fetch globals as configurable accessors that run `install_web_fetch` on first access and then replace themselves with plain data properties. The repo has no lazy-global mechanism today. If the boot difference is around 1 ms or less, skip it.

**D2 (does the VM keep the bytecode, and is mmap worth it?):** Yes, the VM keeps it. `load_module_id` turns the `Vec<u8>` into an `Arc<[u8]>`, which copies it again, so memory briefly peaks at twice the size. It also builds its own constants, function metadata and inline caches. mmap would need uncompressed trailers (larger binaries) and a change to how `ibex-vm` owns module bytes. A 1–3 MiB `.ibc` against a per-tab JS heap of likely tens of MiB is probably under 10% of memory. Skip unless a measured share says otherwise. Removing the extra copy at load is the cheap win.

**F2 (`normalize`):** `normalize` is core ECMA-262, not Intl, so pick option (b): an ASCII fast path that's always on in `ibex-vm`, with the full tables behind a cargo feature. Turn that feature on in `ibex-standalone` and the `ibex` CLI, and leave it off for Exact3 mobile. When it's compiled out, non-ASCII input should throw a clear `RangeError`, not silently return the input unchanged. Prefer `icu_normalizer` so it shares ICU4X data with `ibex-intl`.

**F3 (`Intl.Segmenter`):** Support grapheme granularity only. That's the default for `new Intl.Segmenter()`, which is all `string-width` and `wrap-ansi` need. Word and sentence segmentation pull in dictionary/LSTM data measured in MiB. Put it behind an `ibex-intl` sub-feature, and don't enable the whole of `ibex-intl` in standalone by default. `icu_segmenter` is in `Cargo.lock` only through `textwrap`, so being there says nothing about its cost. One more constraint: standalone exposes no `Intl` today, and an `Intl` that contains only `Segmenter` will break libraries that check `typeof Intl` and then call `NumberFormat` or `DateTimeFormat`. Decide that behaviour explicitly.

**F1 (`\p{Default_Ignorable_Code_Point}`):** Just do it. It's a spec-required binary property, so this is a conformance fix that belongs in core.
