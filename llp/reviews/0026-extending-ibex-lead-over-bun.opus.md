# Panel Review — LLP 0026 Suite (Pass 1, Blind)

- **Seat:** Seat 4 (wt 4) — Opus (`claude -p --model opus --effort xhigh --permission-mode plan`)
- **Date:** 2026-12-09
- **Targets:** `llp/0026-extending-ibex-lead-over-bun.research.md`, `llp/0026.000`–`llp/0026.003`
- **Verbatim output:**

---

## LLP 0026 family: blind panel review

None of the five drafts is ready. I checked every load-bearing claim against the code at `18c57ae` and the baseline data in `bench/coding-harness/history/`. No repo files were modified; a copy of this review is in the plan file.

| Doc | Verdict | Main reason |
|---|---|---|
| **0026** research | **REVISE** | It says why things are slow without measuring it, leaves out the fairer Bun comparison, and skips the required NOT-DOING scope trade |
| **0026.000** | **REVISE** | The S3 regression it sets out to fix is single-run noise; the build-time fix can't reach its target; the wrapper filter would slow richards |
| **0026.001** | **REVISE** (cut §2.3) | The proposed 4 MiB cap causes GC thrash, lazy shims save almost nothing here, idle GC doesn't free malloc pages, and the 4 MiB nursery is ignored |
| **0026.002** | **REVISE** (soundness blockers) | The new loop rule can certify `terminates` for a TypeScript loop that never ends; the `>>> 1` proof ignores trapping adds; the `%` change reverses a deliberate language rule |
| **0026.003** | **REVISE** (security blocker) | A shared temp-directory cache lets anyone inject C into "certified" leaves; the mtime fingerprint is unsound; the real warm-build floor is never addressed |

### Problems in all five
1. **The measurements are mostly single samples.** S2a and S3 run once (`run-bench.mjs:773,819`); S4 is one fleet. Look at S3's phase breakdown, hybrid-128 vs leaves:
   - **SQLite phase:** 21.1 vs 13.4 ms. That is pure host code.
   - **Fuzzy phase:** 23.1 vs 17.1 ms. That is a native `.ibx.ts` leaf, which JS AOT selection doesn't touch.
   - **Bun baseline:** the two Bun arms differ by 51% on the same SQLite code.

   So the "+42% regression" can't be attributed to AOT selection. Every runtime success criterion needs n≥10 runs, the median and a confidence interval.
2. **The fairer comparison is left out.** `bun-aot-emitted` runs the same kernel algorithms as ibex. Against it, ibex-leaves leads S1 by 1.27× (not 1.8×) and S3 by 1.28× (not 1.5×). It **loses** on S4 memory per tab: 11.51 vs 11.34 MiB.
3. **Scope.** `rules/NOT-DOING.md` explicitly keeps "default per-app Clang AOT CLI packaging" off the doing-list, and the project's bar is Exact3 vs Hermes, not Bun. Each sub-RFC needs the one-line "what this unblocks / what comes off" trade:
   - The heap and IbexTS work serve Exact3.
   - The leaf cache and lazy shims only serve the standalone CLI.
4. **Missing field.** None of the drafts has an `Implementer:` line, which RULES.md requires.

### 0026 (research) — changes needed
- **Add the `bun-aot-emitted` column** to the headline table.
- **Report repeat-run variance** for every runtime number.
- **Finding A:**
  - Drop "dead boilerplate". `<async_gen_step>` is the shared async-generator driver and runs on every SSE chunk, because `io-ibex.ts:49` defines `async *[Symbol.asyncIterator]`.
  - Drop the regression attribution (see the noise point above).
- **Finding B:** measure first, using `MallocStackLogging` with `heap`/`malloc_history`.
  - The S4 per-tab number is (N10−N1)/9, and 5 of the 10 tabs are idle (`run-bench.mjs:555`). Idle tabs walk 5,000 files and then sleep; they never fetch (`harness.ts:567-572`).
  - Idle tabs come out at about 11.1 MiB vs 5.47 MiB cold idle. Nothing in 0026.001 addresses that ~5.6 MiB.
- **Finding C:**
  - Test 06 isn't a prover gap. IBX1012 is a deliberate language rule, and the existing autofix already fixes 06 and gets it verified clean (it is the "1/8").
  - The 03 diagnosis contradicts the code at `verify_t1_loops.rs:585-609`.
- **Finding D:** the "~600 ms compile" figure is the whole TypeScript compile, not just `.ibx.ts` work.
  - The non-AOT `ibex-interp` build, which also verifies the `.ibx.ts` files, takes 767 ms.
  - So the AOT cost specific to leaves is only about 250 ms.
- **Fix the sub-RFC order:** measurement first, then 0026.001, 0026.000, 0026.002, 0026.003.

### 0026.000 — changes needed
- **Use an exact-name exclusion list, never a `starts_with('<')` prefix test.** `<driver>`, `<arrow>` and `<class>` contain user code. Merge it with the existing `is_module_glue` list at `lib.rs:134-158` into one helper.
- **Gate the call-only-wrapper filter on large modules.** `compute` doesn't count `GetById`/`PutById` (`select.rs:186-266`), so object-oriented methods score about 0. The filter would drop exactly the richards/fflate helpers that hop expansion was built to pull in (`select.rs:315-318`), bringing back AOT↔interpreter trampolines. The "Mitigation" paragraph is false.
- **Correct "hops 0–2".** This entry has 192 functions, so it is a large module and gets one hop (`select.rs:321`).
- **Replace the 18× estimate.**
  - It isn't conservative. The existing pre-cap uses a 4× lower bound and only fires above 48 candidates (`select.rs:765-787`), which auto mode never produces.
  - At 128 KiB, the 18× rule trims about 11% of the candidate set, so it can't take 11.6 s down to ≤4 s.
  - It is also most wrong where it matters: walkSorted is about 55 KiB of native code for roughly 20 lines.
  - Better: rank by the per-function native size `plan_selective_aot` already measures, and penalise a high native-to-bytecode ratio.
- **Find where the 11.6 s goes.** Count and time the clang invocations; there are at least three full-module compiles in sequence. Reuse the last measured object file for the final link instead of compiling again.
- **Measure S2a after excluding `<async_gen_step>`**, since it is on the hot path.
- **Warn when auto-select picks 0 functions.**

### 0026.001 — changes needed
- **§2.1: keep the existing ceiling and only lower the floor.**
  - The adaptive recompute already exists: `gc.rs:1029-1032` uses `max(live*2, 4 MiB).min(max_heap/2)`.
  - The RFC's formula adds a **4 MiB cap**. With more than 4 MiB of live external buffers, `alloc_external_gc` would then run a full major GC on every allocation (`external.rs:222-229`).
  - Change only the floor, in three places: `gc.rs:150`, `gc.rs:1031` and `gc_snapshot.rs:388`.
- **§2.2: change the idle-GC trigger and actually release memory.**
  - "About to park" (`!progressed`) is true between every streaming chunk (`host/mod.rs:137-143`), so the "zero hot-loop impact" claim is false. Trigger only after a park that times out with no events, and only if something was allocated since the last idle GC.
  - Freeing a `Box<[u8]>` doesn't return pages to the OS. After the GC, call `malloc_zone_pressure_relief(NULL, 0)` on macOS and `malloc_trim(0)` on glibc.
  - Also release the 4 MiB nursery (`gc.rs:27`). It is reset after GC but never madvised (`gc.rs:720,1037`); only from-space is (`gc.rs:1041-1044`). It is a prime unexamined suspect for the idle-tab memory.
  - Use real APIs: `collect_garbage`, `nursery_used` and `external_bytes` don't exist. The real call is `vm.collect_major()` (`vm.rs:1283`).
- **§2.3: cut it.**
  - The lazy shims are tiny: utils 20.6 KB, extras 6.4 KB and sqlite 3.1 KB of bytecode.
  - The harness imports `node:crypto` and `node:sqlite` statically (`io-ibex.ts:4-5`), and the bundler binds those modules at the top of the bundle (`native_resolver.rs:285`, `bundler.rs:444`). So they load at boot anyway; the ceiling is about 1% of a tab.
  - The module-to-shim map is also wrong:
    - `events`, `stream`, `timers` and `timers/promises` are defined in `cli_core.js:684-689`.
    - `querystring`, `stream/web`, `tty` and `console` are missing from the list.
  - If anything replaces it, use build-time shim pruning from the bundler's `used` set, and force eager loading for `--snapshot` builds.
- **Minor fix:** S2a moves 2.96 MiB over the wire, not 4.5.

### 0026.002 — changes needed (soundness)
- **Blocker 1: treating `iv = (iv + K) | 0` as `iv += K` is unsound.**
  - Counted-for emits a 64-bit loop counter that never wraps (`emit_c.rs:1397-1413`), and the DBM steps in i128 (`verify_t1_loops.rs:488`). TypeScript's `| 0` wraps at 2³¹.
  - Counterexample: `for (let i = 0; i < n; i = (i + 2) | 0)` with `n = 2147483647` never terminates in TypeScript but terminates in the C build. `terminates` would be certified falsely.
  - Required:
    - Add the side condition `limit ≤ I32_MAX − K + 1` for `<` (or `≤ I32_MAX − K` for `<=`), and the symmetric condition for downward loops.
    - Restrict the rule to `i32` counters; `u32` counters are allowed today (`check_stmt_for.rs:129`).
- **Blocker 2: the shifted test `i + C < limit` erases a trap.**
  - In `.ibx.ts`, `+` on `i32` traps on overflow (`guide.rs:313`), so rewriting the test to `i < limit − C` removes a trap the source has.
  - `lim` is declared as a 32-bit int (`emit_c.rs:1022`), so `limit − C` must be computed in 64-bit.
  - Every consumer that assumes no offset must be named and updated:
    - the hoisted-guard skip (`emit_c.rs:1033`);
    - the proof that hoisted guards are redundant (`verify_t1_loops.rs:653-672`);
    - the fuel trip count (`emit_c.rs:1259-1273`);
    - the JS emitter, which must stay in step with the C one.
  - Add boundary cases near `I32_MAX` to the `fuzz_diff` differential tests.
- **Blocker 3: the `(lo + hi) >>> 1` proof doesn't match the language.**
  - Only `| 0` and `>>> 0` are recognised as wrapping (`check_expr_ops.rs:23-26,58-60`). In `(lo + hi) >>> 1`, the add is an ordinary trapping `i32` add, so the RFC's u32 argument doesn't apply.
  - Either emit the obligation `lo + hi ≤ I32_MAX` (test 05's `len ≤ 2³⁰` precondition discharges it), or deliberately make `(a + b) >>> k` a wrapping-u32 form.
  - The planned negative test lo=−1, hi=1 isn't a counterexample (the result is 0). Use lo=−1, hi=0, which gives 2147483647.
- **Cut §2.2.2 (`%`).** IBX1012 is a deliberate ban (`check_expr_ops.rs:288-316`, `guide.rs:314,471`, `tests.rs:448`) with an existing `imod` autofix.
- **Find the real causes of 03 and 08** using `--explain` / `--facts-at` traces.
  - For 03: multi-variable facts are already carried across loop bodies (`verify_t1_loops.rs:585-609`).
  - For 08: invariant inference runs with an empty fact store (`verify_t1_loops.rs:469`), which is the more likely culprit.
  - For 08, specify the actual transfer rule: `x := x + y` with `y ∈ [1, 4]` gives `x' − x ∈ [1, 4]`.
- **Make contract-changing autofixes opt-in.**
  - The targeted files are labelled "True defect". Changing `Out` to `InOut`, or adding a `requires`, changes the function's contract.
  - Done automatically, it could "fix" 14 with `requires(len + 1 <= buf.length)`, or fix 12 the same way, while hiding the real bug.
  - Put these behind a `--fix-contracts` flag and score them separately from behaviour-preserving fixes.
- **Avoid overfitting to the 10 target files.** Measure on `dx-heldout/` too (glob_match, utf8_json_scan, varint_rle), and add every adversarial test to `invalid-must-reject/` so the hard soundness gate actually covers the new rules.

### 0026.003 — changes needed (security and correctness)
- **Blocker: the cache directory is trusted code.**
  - A Tier A cache hit skips verification.
  - With the proposed temp-directory fallback, anyone on the machine can plant `<key>.json`; keys are predictable from public sources plus the compiler version. That injects arbitrary C into a "certified" leaf.
  - Required: a per-user `0700` directory with an owner check and no symlinks (`lstat`/`O_NOFOLLOW`), and no temp fallback; disable the cache instead.
- **Blocker: the compiler fingerprint is unsound.**
  - Nix and Homebrew normalise file mtimes, so (length, mtime) can collide.
  - A same-size patch to the verifier keeps the length.
  - Hashing only the first and last pages misses changes in the middle.
  - Use a build-time hash of the ibex-ts/ibex-aot sources plus `Cargo.lock`, or one full SHA-256 of the executable per process.
- **Address the actual warm-build floor.**
  - In leaves-only mode, the main C file embeds the entire bytecode as a hex array (`helpers.rs:141-149`).
  - It is compiled at `-O2` and linked against the runtime static library on every build (`lib.rs:1145-1183`), and any TypeScript edit invalidates it.
  - Embed the bytecode with `.incbin`, `#embed` or `-sectcreate` instead, and compile the main file in parallel with the leaves.
  - Measure the sub-phases (verify / emit / leaf compile / main compile / link) before committing to ≤250 ms.
- **Stabilise leaf names.** The leaf index is part of each leaf's C prefix and cache key (`native_resolver.rs:182-190`), so adding or reordering an import invalidates every later leaf. Derive the prefix from a hash of the canonical relative path.
- **Tier B (object-file) key:** hash the exact compiler argv, the resolved `cc` path, its `--version` output, `SDKROOT` and `MACOSX_DEPLOYMENT_TARGET`, not a hand-picked subset.
- **Also required:**
  - Replay cached warnings on a hit.
  - Put a size bound with eviction on the cache.
  - Add a test that builds the same project from two different directories, to prove outputs don't embed absolute paths (`module_link.rs:597`).

**Recommended order:**
1. A measurement phase first: repeat runs, malloc attribution, build sub-phase timings.
2. 0026.001 §2.1, plus releasing the nursery and malloc pressure relief.
3. 0026.000.
4. 0026.002, split in two:
   - 0026.002a: `decreases` fixes, and the IBX1044 autofix as opt-in.
   - 0026.002b: the counted-for lowering with wrap obligations and differential fuzzing.
5. 0026.003, starting with the bytecode-embedding change.
