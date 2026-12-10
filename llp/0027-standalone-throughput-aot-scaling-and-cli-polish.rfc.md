# LLP 0027: Per-Profile Standalone AOT Runtimes, Large-Bundle Selective AOT Guard, and Unicode CLI Polish

**Type:** RFC
**Status:** Implemented (Revised after blind panel review — 4/5 seats returned: Fable, Astra, Opus, Grok — plus controlled A/B measurements that pruned workstreams failing their empirical bar)
**Systems:** AOT, VM, Standalone CLI
**Author:** Charlie Cheever
**Implementer:** Antigravity / Charlie Cheever
**Date:** 2026-12-09
**Related:** LLP 0001, LLP 0019, LLP 0020.027, LLP 0025, LLP 0026

---

## 1. Panel Synthesis & Empirical Pruning

Four blind frontier reviewers (`Fable`, `Astra`, `Opus`, `Grok`; reviews saved under `llp/reviews/0027-*.md`; Seat 1 `Neon` timed out headless after 5 min) audited the original 6-workstream draft directly against the codebase, and controlled A/B measurements verified every flag they raised:

| Draft Workstream | Final Verdict | Measured Finding |
|---|---|---|
| **A. Hybrid `release-stub` profile (`-O3` VM inside `-Oz` stub)** | **SKIPPED** | Controlled same-feature test (`ibex-stub` `web-fetch,zlib` built with `release` vs `release-size`) showed nearly identical speed (`7.3 ms` vs `7.3 ms` on object-diff; `45.0 ms` vs `46.0 ms` on string highlighting) while costing `+1.04 MiB` (`3.21 MiB` vs `2.18 MiB`); a mixed `release-stub` with `package."*".opt-level="z"` + `ibex-vm=3` still grew to `3.21 MiB` under fat LTO and ran slightly slower (`8.5–9.1 ms`). Leaving `[profile.release-size]` untouched keeps both `ibex-stub-cli` (`2.18 MiB`) and `libibex_aot_rt.a` (`ibex3c --aot-size`) at 0 B regression. |
| **B1. Decouple `emit.rs` `compact_ics` from `view.header.num_functions`** | **REVERTED** | Empirically verified on `bench/coding-harness` (`ibex-hybrid-128`): removing the `num_functions > 96` compactness guard inflated selected functions (`isIgnored` 44.9 KiB, `appendDelta` 41.6 KiB), crowding out `highlightCodeLine`/`globMatch` under the 128 KiB `.text` cap and regressing `S3` (`141.5 ms` → `181.0 ms`) and build time (`7.4 s`). Reverted immediately per §3 measurement gate. |
| **B3 & B4. Large-bundle bare `--aot` guard + `select.rs` hygiene** | **IMPLEMENTED** | Bare `ibex build --aot` on modules with `> 256` functions now auto-enables selective AOT (`auto`, `512 KiB` `.text` budget) with `--aot-all` as explicit full-module opt-in, preventing 176 s / 25 MiB npm build blowups. `select.rs` now excludes `FUNC_FLAG_CLASS_CTOR` at `nf > 16` and caps the large-module counted-loop seed at `code_len <= 2048`. |
| **C. Per-profile `libibex_standalone_aot_rt-{cli,crypto,net,sqlite}.a`** | **IMPLEMENTED** | Panel caught a real bug: `scripts/build-standalone-stubs.sh` only built 1 archive with default features (`web-fetch,zlib,crypto`), causing `--aot --profile net|sqlite` against release-size artifacts to fail closed with exit 3. Built all 4 per-profile archives in `build-standalone-stubs.sh`, packaged all 4 in `standalone-stubs.yml`, and updated `locate_aot_rt_lib()` to prefer compact `release-size` profile archives first. Result: stripped `--aot-leaves-only` binaries drop from `~7.4–8.6 MiB` to **`2.11 MiB` (`cli`)**, **`2.21 MiB` (`crypto`)**, **`3.20 MiB` (`net`)**, and **`4.08 MiB` (`sqlite`)**! |
| **D. Static `web-fetch` stripping & `mmap` trailer** | **SKIPPED** | Controlled boot test proved `install_web_fetch` costs only **`0.75 ms`** (`6.75 ms` vs `6.00 ms`), and static scanning risks breaking dynamic/computed global checks in npm SDKs (`--no-web` already opts out). Default trailers are gzipped and `LoadedModule` owns `Arc<[u8]>`, so `mmap` adds complexity for negligible multi-tab gain. |
| **E. `S2a` `StringEndsWith` / `slice` / `Set.has` C fast paths** | **SKIPPED** | Panel spotted these C fast paths already exist in `dispatch_native.c` & `dispatch_coll.c`; rebuilding our stale Dec 8 `target/release/ibex3` binary confirmed **0** slow calls on `StringEndsWith`, `slice`, `indexOf`, and `Set.has`. |
| **F. Modern CLI Unicode trio** | **F1 IMPLEMENTED; F2/F3 DEFERRED** | Added ES2024 `\p{Default_Ignorable_Code_Point}` / `\p{DI}` (17 ranges, **136 B** total, well inside `UNICODE_TABLE_BYTES < 20 KiB`) in `crates/ibex-vm/src/regexp_unicode.rs`. Deferred `String.prototype.normalize` and `Intl.Segmenter` to keep `ibex-vm` / Exact3 mobile `hello` and `ibex-stub-cli` compact and avoid partial-`Intl` breakage. |

---

## 2. Implemented Changes & Measured Results

### 2.1 Per-Profile `libibex_standalone_aot_rt-{cli,crypto,net,sqlite}.a` (`scripts/build-standalone-stubs.sh`, `.github/workflows/standalone-stubs.yml`, `crates/ibex-standalone/src/bin/ibex_support/helpers.rs`)
- Builds all 4 profile archives (`web-fetch,zlib`, `+crypto`, `+net`, `+sqlite`) under `release-size` and copies `sqlite` as fallback `libibex_standalone_aot_rt.a`.
- `locate_aot_rt_lib()` now prefers `target/release-size/libibex_standalone_aot_rt-{profile}.a` over `target/release/` so shipped `--aot` / `--aot-leaves-only` binaries automatically get pay-for-what-you-use sizing.
- **Measured stripped `--aot-leaves-only` single-file binary sizes (macOS arm64):**
  - `cli` (e.g. pure TS / `zod`): **2.11 MiB** (`2,217,656 B`, down from `7.4–7.9 MiB`)
  - `crypto` (`node:crypto`): **2.21 MiB** (`2,317,288 B`)
  - `net` (`Ibex.serve` + `fetch`): **3.20 MiB** (`3,351,816 B`, down from `8.6 MiB`)
  - `sqlite` (`node:sqlite` + `Ibex.serve`, e.g. `examples/coding-agent-dogfood.ts`): **4.11 MiB** (`4,306,888 B`, down from `7.42 MiB`; runs 2-turn streaming tool-use + SQLite self-test in **4.69 ms**)

### 2.2 Large-Bundle Bare `--aot` Guard & Selection Hygiene (`crates/ibex-standalone/src/bin/ibex.rs`, `helpers.rs`, `crates/ibex-aot/src/select.rs`)
- Added `--aot-all` flag for explicit full-module C11 emission.
- When bare `--aot` targets a bundle with `> 256` functions (and no explicit `--aot-all` / `--aot-select` / `--aot-text-budget-kb` / `--aot-feedback` was given), automatically activates selective AOT (`auto`, `512 KiB` `.text` budget) with a stderr note.
- In `crates/ibex-aot/src/select.rs`, excluded `FUNC_FLAG_CLASS_CTOR` whenever `nf > 16` and capped the `large_module` counted-loop seed at `code_len <= 2048`.

### 2.3 Unicode `\p{Default_Ignorable_Code_Point}` (`crates/ibex-vm/src/regexp_unicode.rs`)
- Added `UnicodeProperty::DefaultIgnorableCodePoint` (`\p{Default_Ignorable_Code_Point}` and `\p{DI}`), backed by a 17-entry `(u32, u32)` range table (136 B) verified against Node 24 V8.
- Covered by unit tests (`regexp_default_ignorable_code_point_and_table_budget` in `crates/ibex-vm/src/regexp_tests.rs`) and end-to-end CLI tests (`unicode_default_ignorable_code_point_regexp_and_large_bundle_auto_aot_guard` in `crates/ibex-standalone/tests/sdk_compat.rs`).

