# Panel Review — LLP 0026 Suite (Pass 1, Blind)

- **Seat:** Seat 3 (wt 3) — Astra (`codex exec -s read-only -m gpt-6-astra -c model_reasoning_effort="max"`)
- **Date:** 2026-12-09
- **Targets:** `llp/0026-extending-ibex-lead-over-bun.research.md`, `llp/0026.000`–`llp/0026.003`
- **Verbatim output:**

---

**None of the five drafts is READY.** The most serious blockers are the wrapping-loop lowering in 0026.002, incomplete cache keys and trust boundaries in 0026.003, and the GC ceiling in 0026.001.

I read all five drafts and checked their implementation claims against the source and saved benchmark results. No files were modified.

| Document | Verdict | Required direction |
|---|---|---|
| [0026](/Users/ccheever/projects/ibex3/llp/0026-extending-ibex-lead-over-bun.research.md) | **REVISE** | Correct the performance narrative, evidence, and priorities. |
| [0026.000](/Users/ccheever/projects/ibex3/llp/0026.000-selective-aot-leaf-and-cost-aware-auto-select.rfc.md) | **REVISE** | Fix selection assumptions and specify a measurable, auto-only cost policy. |
| [0026.001](/Users/ccheever/projects/ibex3/llp/0026.001-adaptive-external-gc-and-lazy-standalone-shims.rfc.md) | **REVISE** | Remove the GC-thrashing design; separate GC, idle collection, and lazy loading. |
| [0026.002](/Users/ccheever/projects/ibex3/llp/0026.002-ibx-ts-tier1-prover-idioms-and-autofix-dx.rfc.md) | **REJECT** | Replace the current arithmetic/lowering specification and repair the corpus assumptions. |
| [0026.003](/Users/ccheever/projects/ibex3/llp/0026.003-incremental-ibx-leaf-object-cache.rfc.md) | **REVISE** | Specify complete dependency/toolchain keys and a trustworthy cache boundary. |

**0026 — the headline conceals a substantial runtime deficit.**

- **“Beats Bun across every runtime metric” is false.** The saved baseline reports S2a wall time of **51.434 ms for leaves versus 12.693 ms for Bun**. S2b plain-64 wall time is **1,940.554 versus 477.282 ms**; even its timed processing subtotal is slower, **93.595 versus 84.608 ms**. These are approximately fourfold end-to-end deficits, absent from the parent’s table. See the [Bun measurements](/Users/ccheever/projects/ibex3/bench/coding-harness/history/2026-12-09-179a7af.json:29) and [leaves measurements](/Users/ccheever/projects/ibex3/bench/coding-harness/history/2026-12-09-179a7af.json:410).

- **The measurement labels overstate what was measured.** `totalCpuMs` sums elapsed-time spans around copying/scanning/decoding, beginning *after* `await iter.next()`. It excludes substantial host/network/allocation work. Its p99 derives from apportioned batch timings, rather than individual token latencies. The “Farkas discharge” score similarly counts all reported proved/residual obligations without identifying Farkas proofs. Rename these metrics or measure the claimed quantities. Sources: [stream timing](/Users/ccheever/projects/ibex3/bench/coding-harness/core/harness.ts:136), [DX scoring](/Users/ccheever/projects/ibex3/bench/coding-harness/dx-score.mjs:58).

- **The causal evidence is insufficient.** The saved build/S2a/S3 measurements support the reported differences, but those scenarios are single samples per arm. Native `.text` size does not establish syscall dominance or explain the S3 slowdown. I found no retained raw report supporting the exact function-size or `Malloc Small` breakdowns outside the drafts. Also, the runner checks digest parity for S1–S3, **not S4**. Sources: [measurement loop](/Users/ccheever/projects/ibex3/bench/coding-harness/run-bench.mjs:740), [parity checks](/Users/ccheever/projects/ibex3/bench/coding-harness/run-bench.mjs:840).

**To reach READY:** include the omitted wall-time results; retain raw profiles; distinguish observations from causal hypotheses; use repeated/interleaved measurements with tolerances. Investigate the streaming wall-time deficit before declaring the remaining work primarily about extending an existing lead. Reconcile the parent’s ≥25% memory target with the child’s ≥20% target.

**0026.000 — useful direction, but several implementation assumptions are wrong.**

- **Call-heavy candidates are already penalized.** Large-module seed selection already imposes call-count, code-size, and density gates. `compute` is a weighted score—operations add 6 or 10—not an instruction count. The proposed `compute >= calls * 16` needs calibration against actual candidates; it does not establish that `walkSorted` will be excluded. Large modules also expand only **one** call-graph hop. See [existing scoring and gates](/Users/ccheever/projects/ibex3/crates/ibex-aot/src/select.rs:183).

- **Filtering seeds and hops misses a resurrection path.** When a small module has no seeds, the fallback admits every eligible loop-bearing function without applying the name exclusions. A shared eligibility predicate must cover seeds, fallback, and expansion. Otherwise the proposed exclusions and empty-selection behavior are inconsistent. See [fallback selection](/Users/ccheever/projects/ibex3/crates/ibex-aot/src/select.rs:306).

- **The SEAM matcher targets the wrong emitted shape.** Production wrappers bind `__ibx_raw_<name>`, handle native decline, and fall back to `__ibxImpl`; they are not direct `__ibex_seam_call` forwarders. Specify recognition against actual generated wrappers, including JS-only exports and fallback execution. See [wrapper emission](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/emit_seam_v3.rs:418).

- **The pre-cap needs an explicit policy boundary and evidence.** `plan_selective_aot` receives a manifest without distinguishing auto selection from explicit manifests/profiles. Its existing pre-cap only activates above 48 candidates, while auto already selects at most 48. The 20 KiB bytecode guard also permits an oversized first candidate. Specify where auto provenance enters the planner, how oversized candidates are skipped, and how explicit selections retain their behavior. An 18× estimate and 2.5× budget allowance alone do not justify the promised 2.9× speedup. See [auto limits](/Users/ccheever/projects/ibex3/crates/ibex-aot/src/select.rs:394) and [planner pre-cap](/Users/ccheever/projects/ibex3/crates/ibex-aot/src/select.rs:689).

The empty-function runtime path already exists and checks ABI/module identity. Preserve that validation and the planner’s legitimate failure when unavoidable object text exceeds the budget. See [empty AOT execution](/Users/ccheever/projects/ibex3/crates/ibex-standalone-aot-rt/src/lib.rs:173).

**To reach READY:** narrow the first change to consistent exclusions and calibrated candidate limiting. Require before/after candidate reports, measurement-compilation timings, small-module fallback tests, actual SEAM-wrapper fixtures, and async-heavy/pure-JS performance coverage. Treat runtime helpers as potentially useful code whose exclusion needs performance evidence.

**0026.001 — the proposed “adaptive” threshold introduces pathological collection.**

- **The 4 MiB value is already an adaptive floor.** After major GC, current code sets the threshold to `max(2 × surviving external bytes, 4 MiB)`, limited by half the heap budget. The RFC changes 4 MiB into a **ceiling**. With a sufficiently large heap and 5 MiB of live external buffers, every subsequent small allocation exceeds that ceiling and triggers another major collection. The promised avoidance of thrashing is therefore false. Sources: [post-GC threshold](/Users/ccheever/projects/ibex3/crates/ibex-heap/src/gc.rs:1022), [allocation trigger](/Users/ccheever/projects/ibex3/crates/ibex-heap/src/external.rs:222).

  Start by lowering the existing floor without imposing that ceiling. If a ceiling remains, collection must depend on allocation debt/headroom so a collection that frees nothing does not immediately retrigger. Snapshot restoration also assigns `external_bytes` *after* the current threshold initialization; recompute from restored bytes, not stale state. See [restore ordering](/Users/ccheever/projects/ibex3/crates/ibex-heap/src/gc_snapshot.rs:387).

- **The memory and pause calculations are incorrect or unsupported.** The stream consumer holds a 128 KiB byte buffer **plus a 256 KiB `outSpans` array**, before chunks and other objects. Its minimum scratch-buffer live set already exceeds the claimed `<256 KiB`. S2a records 3,106,192 wire bytes, not approximately 4.5 MiB. Neither “eight collections” nor “<0.1 ms major sweep” follows from these numbers. See [scratch allocations](/Users/ccheever/projects/ibex3/bench/coding-harness/core/harness.ts:114).

  `advise_dontneed` releases retired **cage semispace pages**. Dead external backing is dropped through the allocator; that does not promise immediate release of `Malloc Small` pages, atoms, shapes, or host allocations. The draft conflates these mechanisms. See [external sweep and cage advice](/Users/ccheever/projects/ibex3/crates/ibex-heap/src/gc.rs:988).

- **`!progressed` does not mean no active timer/microtask work occurred.** It only records whether queued host events were drained. Timers and microtasks run before that variable is assigned. Furthermore, a long-lived ≥256 KiB buffer can cause repeated idle collections every 250 ms despite no intervening allocation. Use allocation debt, actual activity, and timer slack; call the existing between-turn `Vm::collect_major()` API. Sources: [event-loop ordering](/Users/ccheever/projects/ibex3/crates/ibex-standalone/src/host/mod.rs:102), [safe collection API](/Users/ccheever/projects/ibex3/crates/ibex-vm/src/vm.rs:1281).

- **The lazy-module design has concrete integration failures.** Both resolver paths eagerly read `__ibex_node_modules[...]` during module evaluation. The benchmark statically imports crypto and sqlite, so their getters would fire at startup in every mode. Lazy loading those groups cannot simply be credited with the proposed benchmark savings. Sources: [native bridge](/Users/ccheever/projects/ibex3/crates/ibex-standalone/src/native_resolver.rs:270), [bundler bridge](/Users/ccheever/projects/ibex3/crates/ibex-standalone/src/bundler.rs:443), [benchmark imports](/Users/ccheever/projects/ibex3/bench/coding-harness/shims/io-ibex.ts:1).

  The module ownership map is also wrong: events, stream, timers, and timers/promises belong to core. Utils supplies omitted entries including querystring, stream/web, tty, and console. Replacing core entries with utils getters can lose the actual objects. Existing shim initializers assign directly to registry properties; **configurable getter-only properties still reject those assignments in strict code**. Define a publication mechanism plus loading/loaded/failed states. Preserve feature-dependent module availability: extras and sqlite are currently conditionally compiled, not unconditional. Sources: [core registry](/Users/ccheever/projects/ibex3/crates/ibex-standalone/js/cli_core.js:677), [utils publication](/Users/ccheever/projects/ibex3/crates/ibex-standalone/js/cli_utils.js:509), [feature gates](/Users/ccheever/projects/ibex3/crates/ibex-standalone/src/host/mod.rs:640).

**IBS0 needs a chosen design, not “ensure everything or preserve getters cleanly.”** Capture initializes the host and executes module initialization before serialization. Restore re-registers the dispatcher and refreshes the serialized handle; dispatcher registration alone does not establish correct lazy state, captured bridge roots, or post-restore initialization. Choose eager loading at capture for the first version, or specify serialized lazy state and test none/some/all-loaded snapshots, first access after restore, object identity, feature profiles, and initialization failure. See [capture](/Users/ccheever/projects/ibex3/crates/ibex-standalone/src/bin/ibex_support/helpers.rs:421) and [restore](/Users/ccheever/projects/ibex3/crates/ibex-standalone/src/host/mod.rs:307).

**To reach READY:** split this into independently measured changes. Lowering the external-GC floor is the smallest experiment. Defer idle GC and lazy shims until their incremental benefit and precise lifecycle are established.

**0026.002 — the current specification can change program semantics and certify invalid claims.**

**1. Wrapping updates cannot be lowered “identically” to existing counted updates.**

Current C emission uses an `int64_t` induction variable; the verifier models the backedge as mathematical addition. Consider:

```ts
for (let i: i32 = 2147483646;
     i < 2147483647;
     i = (i + 2) | 0) {
}
```

The source wraps to `I32_MIN` and cycles through even signed values forever; it never reaches the odd upper bound. The current widened counted-loop representation executes one iteration.

Require proof that **every executed update, including the last update and every `continue` edge, cannot wrap**, or introduce an explicitly wrapping representation and verifier/backend semantics. `iv = iv + K` also requires preserving checked-overflow behavior. Shifted tests must preserve arithmetic on the initial and final false tests—not merely establish safe body bounds. Keep the current signedness, immutable-IV, and limit-mutation restrictions. Sources: [counted lowering](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/check_stmt_for.rs:122), [mathematical backedge](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/verify_t1_loops.rs:484), [widened C emission](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/emit_c.rs:1397).

**2. The midpoint theorem is mathematically correct, but its application to this IR is underspecified.**

For non-negative i32 operands, the sum fits u32. However, this compiler lowers bare i32 `+` as **exact-or-trap i32 arithmetic**. The outer shift/cast in `((lo + hi) >>> 1) | 0` does not make the inner addition wrapping. For example, `lo=1,500,000,000`, `hi=2,000,000,000` overflows that checked addition.

Require `lo + hi <= I32_MAX` for the checked-i32 form, or specify an explicitly unsigned/wrapping form with corresponding semantics. Preserve the separate overflow obligation. The corpus’s `len <= 2^30` restriction supports a narrower useful rule; requiring each operand ≤`I32_MAX/2` unnecessarily misses its upper boundary. Also preserve pre-assignment variable versions: the existing midpoint transfer explicitly avoids the unsound self-assignment constraint `hi - hi <= -1`. Sources: [arithmetic lowering](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/check_expr_ops.rs:716), [existing midpoint transfer](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/verify_t1_eval.rs:943).

**3. Two claimed “sound” positive specimens violate their `no-trap` contracts.**

- RLE evaluates checked `di + runLen` before deciding to return. Allowed values such as `di=2,147,483,640`, `runLen=255`, `dstCap=I32_MAX` overflow.
- UTF-8 evaluates checked `i + step` before clamping. `i=I32_MAX-1`, `len=I32_MAX`, `step=4` overflows.

These contracts do not impose smaller bounds. Rewrite the guards as `runLen > dstCap - di` and `step > len - i` under proven cursor bounds, or explicitly narrow the input contracts. Preserve the original specimens as rejection cases and version the corrected positive corpus. **Do not make the compiler accept the originals to achieve 7/10.** Sources: [RLE specimen](/Users/ccheever/projects/ibex3/bench/coding-harness/dx-corpus/valid-rejected/03_rle_decode_two_cursors.ibx.ts:4), [UTF-8 specimen](/Users/ccheever/projects/ibex3/bench/coding-harness/dx-corpus/valid-rejected/08_utf8_lead_multibyte_skip.ibx.ts:4).

**4. Much of the proposed missing machinery already exists.**

- `%` triggers a deliberate language restriction, with an existing edit to `imod`; `/` is likewise restricted. The saved modulo specimen already repairs successfully.
- Non-negative remainder bounds already exist.
- Variable-step relational transfer already exists, conditional on no wrap.
- General multi-variable guard facts and preservation of facts over unmodified variables across counted loops already exist.

Trace the actual failing obligation and state before proposing replacement machinery. Constant-offset difference measures are a credible narrow extension; retain non-negativity checks and verification of every backedge. Sources: [operator restriction](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/check_expr_ops.rs:288), [existing transfers](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/verify_t1_eval.rs:989), [guard facts](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/verify_farkas.rs:611), [loop fact preservation](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/verify_t1_loops.rs:585), [decreases verification](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/verify_summary.rs:796).

**5. “Zero-TCB” and the soundness gate are overstated.**

The Farkas checker validates combinations of supplied hypotheses; it does not prove that newly inserted DBM facts correctly describe wrapping machine arithmetic. New transfer rules require semantic justification.

More seriously, the scorecard uses combined `--verify` success. That command runs falsification after certification. An incorrect certification acceptance followed by a falsifier finding—or a falsifier execution failure—still counts as rejection. Record certification acceptance separately and fail the soundness test on any invalid specimen accepted by certification, irrespective of later checks. Sources: [Farkas checker](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/verify_farkas.rs:128), [scorecard acceptance](/Users/ccheever/projects/ibex3/bench/coding-harness/dx-score.mjs:53), [post-certification falsifier](/Users/ccheever/projects/ibex3/crates/ibex-compiler-cli/src/ibx_cli.rs:1011).

Add boundary cases for signed/unsigned limits, inclusive guards, wraparound, self-assignment, modified/aliased facts, and early continues. The proposed negative midpoint example `lo=-1, hi=1` actually satisfies the desired bound; use a genuinely violating example such as `lo=-2, hi=1`.

**6. Autofixing contracts is not mechanically semantics-preserving.**

`strengthen_requires` already explicitly warns that it strengthens the API contract. `Out → InOut` changes the parameter’s declared access requirements. Keep these as suggestions or an explicit contract-changing fix category, validate callers, and score preserved behavior/input domains—not merely whether the rewritten program certifies. See [repair warning](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/repair_packet.rs:478).

**To reach READY:** replace this draft with a narrower design covering proven non-wrapping loop recognition, the bounded midpoint case, and affine-offset decreases. Correct the corpus and certification gate first. Separate language syntax changes and contract-changing autofixes from verifier improvements.

**0026.003 — caching is justified, but the specified keys and security guarantees are insufficient.**

- **Tier A omits supported dependencies.** The actual module linker accepts relative `.ts` imports as well as `.ibx.ts`. Editing an imported `helper.ts` can therefore leave the proposed key unchanged while changing certified code. A cached list of old canonical files also misses a symlink retarget when those old files remain unchanged. Reuse the real resolver and hash its complete resolved dependency graph, including resolution identities, relevant type imports, embedded-library identity, and the exact source snapshot consumed by compilation. See [supported imports](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/module_link.rs:712) and [canonical resolution](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/module_link.rs:870).

- **Compiler fingerprints do not provide the claimed guarantee.** Version/git/profile, `(mtime,len)`, and first/last-page hashes can all remain unchanged while compiler behavior changes. Make a full executable/content build identity mandatory and remove the weaker alternatives.

- **Tier B does not identify the actual compilation.** The implementation uses `opts.cc`, which need not be `clang`. Key the resolved compiler identity, complete compile recipe, effective target/CPU, and relevant SDK/header/environment inputs—or sanitize those inputs explicitly. A single `clang --version` string cannot cover this. See [compiler invocation and flags](/Users/ccheever/projects/ibex3/crates/ibex-aot/src/lib.rs:1091).

- **Hex filenames do not prevent symlink attacks or cache poisoning.** Existing cache roots, parents, and entries can be symlinks. A valid-looking poisoned Tier A payload bypasses certification; a poisoned object supplies native code. Define the cache as a private, owner-validated trusted directory, enforce safe file access and exclusive temporary creation, and prevent replacement between validation and linking. Validate schema/key/payload integrity. Checksums detect corruption; they do not authenticate data supplied by an untrusted writer. Recompute the first-party/native eligibility decision before accepting any cache result, preserving the existing [native provenance restriction](/Users/ccheever/projects/ibex3/crates/ibex-standalone/src/native_resolver.rs:159).

- **Atomic rename is only part of failure handling.** Specify unwritable/full caches, corrupt objects, concurrent publication, and cache-induced linker failure. Those should fall back to uncached compilation without masking genuine compiler errors. Use bounded compilation concurrency. The bit-identical final-binary promise also needs deterministic source paths and toolchain behavior, particularly with sanitizer source-location metadata; semantic parity and reproducible binaries should have distinct acceptance criteria.

The underlying performance premise is credible: certification/emission repeats across builds, and leaf compilation is serial. My read-only timing sample measured roughly **604 ms** for the no-emission build path, with **Myers certification alone around 548 ms**. That supports prioritizing Tier A. It does not establish how much of the remaining roughly 420 ms is parallelizable leaf compilation versus application compilation/linking.

**To reach READY:** specify complete keys, cache ownership/trust, race-safe publication/use, and fallback behavior. Add invalidation cases for `.ts` dependencies, symlink retargets, dirty compiler rebuilds, alternate compilers/SDKs, and first-party provenance changes. Measure Tier A, Tier B, and parallel compilation independently before committing to ≤250 ms.

I would order the work as: correct the benchmark and certification measurements; implement the smallest selective-AOT and GC-floor experiments; implement a properly specified certification cache; then revisit lazy shims, idle GC, and the narrowed prover work.

Verification used source inspection and existing release binaries. Direct, non-emitting certification reproduced **2/10 positive specimens accepted and 0/14 negative specimens accepted**. I did not rebuild or run the file-producing benchmark/full test suites.
tokens used
365,312
**None of the five drafts is READY.** The most serious blockers are the wrapping-loop lowering in 0026.002, incomplete cache keys and trust boundaries in 0026.003, and the GC ceiling in 0026.001.

I read all five drafts and checked their implementation claims against the source and saved benchmark results. No files were modified.

| Document | Verdict | Required direction |
|---|---|---|
| [0026](/Users/ccheever/projects/ibex3/llp/0026-extending-ibex-lead-over-bun.research.md) | **REVISE** | Correct the performance narrative, evidence, and priorities. |
| [0026.000](/Users/ccheever/projects/ibex3/llp/0026.000-selective-aot-leaf-and-cost-aware-auto-select.rfc.md) | **REVISE** | Fix selection assumptions and specify a measurable, auto-only cost policy. |
| [0026.001](/Users/ccheever/projects/ibex3/llp/0026.001-adaptive-external-gc-and-lazy-standalone-shims.rfc.md) | **REVISE** | Remove the GC-thrashing design; separate GC, idle collection, and lazy loading. |
| [0026.002](/Users/ccheever/projects/ibex3/llp/0026.002-ibx-ts-tier1-prover-idioms-and-autofix-dx.rfc.md) | **REJECT** | Replace the current arithmetic/lowering specification and repair the corpus assumptions. |
| [0026.003](/Users/ccheever/projects/ibex3/llp/0026.003-incremental-ibx-leaf-object-cache.rfc.md) | **REVISE** | Specify complete dependency/toolchain keys and a trustworthy cache boundary. |

**0026 — the headline conceals a substantial runtime deficit.**

- **“Beats Bun across every runtime metric” is false.** The saved baseline reports S2a wall time of **51.434 ms for leaves versus 12.693 ms for Bun**. S2b plain-64 wall time is **1,940.554 versus 477.282 ms**; even its timed processing subtotal is slower, **93.595 versus 84.608 ms**. These are approximately fourfold end-to-end deficits, absent from the parent’s table. See the [Bun measurements](/Users/ccheever/projects/ibex3/bench/coding-harness/history/2026-12-09-179a7af.json:29) and [leaves measurements](/Users/ccheever/projects/ibex3/bench/coding-harness/history/2026-12-09-179a7af.json:410).

- **The measurement labels overstate what was measured.** `totalCpuMs` sums elapsed-time spans around copying/scanning/decoding, beginning *after* `await iter.next()`. It excludes substantial host/network/allocation work. Its p99 derives from apportioned batch timings, rather than individual token latencies. The “Farkas discharge” score similarly counts all reported proved/residual obligations without identifying Farkas proofs. Rename these metrics or measure the claimed quantities. Sources: [stream timing](/Users/ccheever/projects/ibex3/bench/coding-harness/core/harness.ts:136), [DX scoring](/Users/ccheever/projects/ibex3/bench/coding-harness/dx-score.mjs:58).

- **The causal evidence is insufficient.** The saved build/S2a/S3 measurements support the reported differences, but those scenarios are single samples per arm. Native `.text` size does not establish syscall dominance or explain the S3 slowdown. I found no retained raw report supporting the exact function-size or `Malloc Small` breakdowns outside the drafts. Also, the runner checks digest parity for S1–S3, **not S4**. Sources: [measurement loop](/Users/ccheever/projects/ibex3/bench/coding-harness/run-bench.mjs:740), [parity checks](/Users/ccheever/projects/ibex3/bench/coding-harness/run-bench.mjs:840).

**To reach READY:** include the omitted wall-time results; retain raw profiles; distinguish observations from causal hypotheses; use repeated/interleaved measurements with tolerances. Investigate the streaming wall-time deficit before declaring the remaining work primarily about extending an existing lead. Reconcile the parent’s ≥25% memory target with the child’s ≥20% target.

**0026.000 — useful direction, but several implementation assumptions are wrong.**

- **Call-heavy candidates are already penalized.** Large-module seed selection already imposes call-count, code-size, and density gates. `compute` is a weighted score—operations add 6 or 10—not an instruction count. The proposed `compute >= calls * 16` needs calibration against actual candidates; it does not establish that `walkSorted` will be excluded. Large modules also expand only **one** call-graph hop. See [existing scoring and gates](/Users/ccheever/projects/ibex3/crates/ibex-aot/src/select.rs:183).

- **Filtering seeds and hops misses a resurrection path.** When a small module has no seeds, the fallback admits every eligible loop-bearing function without applying the name exclusions. A shared eligibility predicate must cover seeds, fallback, and expansion. Otherwise the proposed exclusions and empty-selection behavior are inconsistent. See [fallback selection](/Users/ccheever/projects/ibex3/crates/ibex-aot/src/select.rs:306).

- **The SEAM matcher targets the wrong emitted shape.** Production wrappers bind `__ibx_raw_<name>`, handle native decline, and fall back to `__ibxImpl`; they are not direct `__ibex_seam_call` forwarders. Specify recognition against actual generated wrappers, including JS-only exports and fallback execution. See [wrapper emission](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/emit_seam_v3.rs:418).

- **The pre-cap needs an explicit policy boundary and evidence.** `plan_selective_aot` receives a manifest without distinguishing auto selection from explicit manifests/profiles. Its existing pre-cap only activates above 48 candidates, while auto already selects at most 48. The 20 KiB bytecode guard also permits an oversized first candidate. Specify where auto provenance enters the planner, how oversized candidates are skipped, and how explicit selections retain their behavior. An 18× estimate and 2.5× budget allowance alone do not justify the promised 2.9× speedup. See [auto limits](/Users/ccheever/projects/ibex3/crates/ibex-aot/src/select.rs:394) and [planner pre-cap](/Users/ccheever/projects/ibex3/crates/ibex-aot/src/select.rs:689).

The empty-function runtime path already exists and checks ABI/module identity. Preserve that validation and the planner’s legitimate failure when unavoidable object text exceeds the budget. See [empty AOT execution](/Users/ccheever/projects/ibex3/crates/ibex-standalone-aot-rt/src/lib.rs:173).

**To reach READY:** narrow the first change to consistent exclusions and calibrated candidate limiting. Require before/after candidate reports, measurement-compilation timings, small-module fallback tests, actual SEAM-wrapper fixtures, and async-heavy/pure-JS performance coverage. Treat runtime helpers as potentially useful code whose exclusion needs performance evidence.

**0026.001 — the proposed “adaptive” threshold introduces pathological collection.**

- **The 4 MiB value is already an adaptive floor.** After major GC, current code sets the threshold to `max(2 × surviving external bytes, 4 MiB)`, limited by half the heap budget. The RFC changes 4 MiB into a **ceiling**. With a sufficiently large heap and 5 MiB of live external buffers, every subsequent small allocation exceeds that ceiling and triggers another major collection. The promised avoidance of thrashing is therefore false. Sources: [post-GC threshold](/Users/ccheever/projects/ibex3/crates/ibex-heap/src/gc.rs:1022), [allocation trigger](/Users/ccheever/projects/ibex3/crates/ibex-heap/src/external.rs:222).

  Start by lowering the existing floor without imposing that ceiling. If a ceiling remains, collection must depend on allocation debt/headroom so a collection that frees nothing does not immediately retrigger. Snapshot restoration also assigns `external_bytes` *after* the current threshold initialization; recompute from restored bytes, not stale state. See [restore ordering](/Users/ccheever/projects/ibex3/crates/ibex-heap/src/gc_snapshot.rs:387).

- **The memory and pause calculations are incorrect or unsupported.** The stream consumer holds a 128 KiB byte buffer **plus a 256 KiB `outSpans` array**, before chunks and other objects. Its minimum scratch-buffer live set already exceeds the claimed `<256 KiB`. S2a records 3,106,192 wire bytes, not approximately 4.5 MiB. Neither “eight collections” nor “<0.1 ms major sweep” follows from these numbers. See [scratch allocations](/Users/ccheever/projects/ibex3/bench/coding-harness/core/harness.ts:114).

  `advise_dontneed` releases retired **cage semispace pages**. Dead external backing is dropped through the allocator; that does not promise immediate release of `Malloc Small` pages, atoms, shapes, or host allocations. The draft conflates these mechanisms. See [external sweep and cage advice](/Users/ccheever/projects/ibex3/crates/ibex-heap/src/gc.rs:988).

- **`!progressed` does not mean no active timer/microtask work occurred.** It only records whether queued host events were drained. Timers and microtasks run before that variable is assigned. Furthermore, a long-lived ≥256 KiB buffer can cause repeated idle collections every 250 ms despite no intervening allocation. Use allocation debt, actual activity, and timer slack; call the existing between-turn `Vm::collect_major()` API. Sources: [event-loop ordering](/Users/ccheever/projects/ibex3/crates/ibex-standalone/src/host/mod.rs:102), [safe collection API](/Users/ccheever/projects/ibex3/crates/ibex-vm/src/vm.rs:1281).

- **The lazy-module design has concrete integration failures.** Both resolver paths eagerly read `__ibex_node_modules[...]` during module evaluation. The benchmark statically imports crypto and sqlite, so their getters would fire at startup in every mode. Lazy loading those groups cannot simply be credited with the proposed benchmark savings. Sources: [native bridge](/Users/ccheever/projects/ibex3/crates/ibex-standalone/src/native_resolver.rs:270), [bundler bridge](/Users/ccheever/projects/ibex3/crates/ibex-standalone/src/bundler.rs:443), [benchmark imports](/Users/ccheever/projects/ibex3/bench/coding-harness/shims/io-ibex.ts:1).

  The module ownership map is also wrong: events, stream, timers, and timers/promises belong to core. Utils supplies omitted entries including querystring, stream/web, tty, and console. Replacing core entries with utils getters can lose the actual objects. Existing shim initializers assign directly to registry properties; **configurable getter-only properties still reject those assignments in strict code**. Define a publication mechanism plus loading/loaded/failed states. Preserve feature-dependent module availability: extras and sqlite are currently conditionally compiled, not unconditional. Sources: [core registry](/Users/ccheever/projects/ibex3/crates/ibex-standalone/js/cli_core.js:677), [utils publication](/Users/ccheever/projects/ibex3/crates/ibex-standalone/js/cli_utils.js:509), [feature gates](/Users/ccheever/projects/ibex3/crates/ibex-standalone/src/host/mod.rs:640).

**IBS0 needs a chosen design, not “ensure everything or preserve getters cleanly.”** Capture initializes the host and executes module initialization before serialization. Restore re-registers the dispatcher and refreshes the serialized handle; dispatcher registration alone does not establish correct lazy state, captured bridge roots, or post-restore initialization. Choose eager loading at capture for the first version, or specify serialized lazy state and test none/some/all-loaded snapshots, first access after restore, object identity, feature profiles, and initialization failure. See [capture](/Users/ccheever/projects/ibex3/crates/ibex-standalone/src/bin/ibex_support/helpers.rs:421) and [restore](/Users/ccheever/projects/ibex3/crates/ibex-standalone/src/host/mod.rs:307).

**To reach READY:** split this into independently measured changes. Lowering the external-GC floor is the smallest experiment. Defer idle GC and lazy shims until their incremental benefit and precise lifecycle are established.

**0026.002 — the current specification can change program semantics and certify invalid claims.**

**1. Wrapping updates cannot be lowered “identically” to existing counted updates.**

Current C emission uses an `int64_t` induction variable; the verifier models the backedge as mathematical addition. Consider:

```ts
for (let i: i32 = 2147483646;
     i < 2147483647;
     i = (i + 2) | 0) {
}
```

The source wraps to `I32_MIN` and cycles through even signed values forever; it never reaches the odd upper bound. The current widened counted-loop representation executes one iteration.

Require proof that **every executed update, including the last update and every `continue` edge, cannot wrap**, or introduce an explicitly wrapping representation and verifier/backend semantics. `iv = iv + K` also requires preserving checked-overflow behavior. Shifted tests must preserve arithmetic on the initial and final false tests—not merely establish safe body bounds. Keep the current signedness, immutable-IV, and limit-mutation restrictions. Sources: [counted lowering](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/check_stmt_for.rs:122), [mathematical backedge](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/verify_t1_loops.rs:484), [widened C emission](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/emit_c.rs:1397).

**2. The midpoint theorem is mathematically correct, but its application to this IR is underspecified.**

For non-negative i32 operands, the sum fits u32. However, this compiler lowers bare i32 `+` as **exact-or-trap i32 arithmetic**. The outer shift/cast in `((lo + hi) >>> 1) | 0` does not make the inner addition wrapping. For example, `lo=1,500,000,000`, `hi=2,000,000,000` overflows that checked addition.

Require `lo + hi <= I32_MAX` for the checked-i32 form, or specify an explicitly unsigned/wrapping form with corresponding semantics. Preserve the separate overflow obligation. The corpus’s `len <= 2^30` restriction supports a narrower useful rule; requiring each operand ≤`I32_MAX/2` unnecessarily misses its upper boundary. Also preserve pre-assignment variable versions: the existing midpoint transfer explicitly avoids the unsound self-assignment constraint `hi - hi <= -1`. Sources: [arithmetic lowering](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/check_expr_ops.rs:716), [existing midpoint transfer](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/verify_t1_eval.rs:943).

**3. Two claimed “sound” positive specimens violate their `no-trap` contracts.**

- RLE evaluates checked `di + runLen` before deciding to return. Allowed values such as `di=2,147,483,640`, `runLen=255`, `dstCap=I32_MAX` overflow.
- UTF-8 evaluates checked `i + step` before clamping. `i=I32_MAX-1`, `len=I32_MAX`, `step=4` overflows.

These contracts do not impose smaller bounds. Rewrite the guards as `runLen > dstCap - di` and `step > len - i` under proven cursor bounds, or explicitly narrow the input contracts. Preserve the original specimens as rejection cases and version the corrected positive corpus. **Do not make the compiler accept the originals to achieve 7/10.** Sources: [RLE specimen](/Users/ccheever/projects/ibex3/bench/coding-harness/dx-corpus/valid-rejected/03_rle_decode_two_cursors.ibx.ts:4), [UTF-8 specimen](/Users/ccheever/projects/ibex3/bench/coding-harness/dx-corpus/valid-rejected/08_utf8_lead_multibyte_skip.ibx.ts:4).

**4. Much of the proposed missing machinery already exists.**

- `%` triggers a deliberate language restriction, with an existing edit to `imod`; `/` is likewise restricted. The saved modulo specimen already repairs successfully.
- Non-negative remainder bounds already exist.
- Variable-step relational transfer already exists, conditional on no wrap.
- General multi-variable guard facts and preservation of facts over unmodified variables across counted loops already exist.

Trace the actual failing obligation and state before proposing replacement machinery. Constant-offset difference measures are a credible narrow extension; retain non-negativity checks and verification of every backedge. Sources: [operator restriction](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/check_expr_ops.rs:288), [existing transfers](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/verify_t1_eval.rs:989), [guard facts](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/verify_farkas.rs:611), [loop fact preservation](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/verify_t1_loops.rs:585), [decreases verification](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/verify_summary.rs:796).

**5. “Zero-TCB” and the soundness gate are overstated.**

The Farkas checker validates combinations of supplied hypotheses; it does not prove that newly inserted DBM facts correctly describe wrapping machine arithmetic. New transfer rules require semantic justification.

More seriously, the scorecard uses combined `--verify` success. That command runs falsification after certification. An incorrect certification acceptance followed by a falsifier finding—or a falsifier execution failure—still counts as rejection. Record certification acceptance separately and fail the soundness test on any invalid specimen accepted by certification, irrespective of later checks. Sources: [Farkas checker](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/verify_farkas.rs:128), [scorecard acceptance](/Users/ccheever/projects/ibex3/bench/coding-harness/dx-score.mjs:53), [post-certification falsifier](/Users/ccheever/projects/ibex3/crates/ibex-compiler-cli/src/ibx_cli.rs:1011).

Add boundary cases for signed/unsigned limits, inclusive guards, wraparound, self-assignment, modified/aliased facts, and early continues. The proposed negative midpoint example `lo=-1, hi=1` actually satisfies the desired bound; use a genuinely violating example such as `lo=-2, hi=1`.

**6. Autofixing contracts is not mechanically semantics-preserving.**

`strengthen_requires` already explicitly warns that it strengthens the API contract. `Out → InOut` changes the parameter’s declared access requirements. Keep these as suggestions or an explicit contract-changing fix category, validate callers, and score preserved behavior/input domains—not merely whether the rewritten program certifies. See [repair warning](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/repair_packet.rs:478).

**To reach READY:** replace this draft with a narrower design covering proven non-wrapping loop recognition, the bounded midpoint case, and affine-offset decreases. Correct the corpus and certification gate first. Separate language syntax changes and contract-changing autofixes from verifier improvements.

**0026.003 — caching is justified, but the specified keys and security guarantees are insufficient.**

- **Tier A omits supported dependencies.** The actual module linker accepts relative `.ts` imports as well as `.ibx.ts`. Editing an imported `helper.ts` can therefore leave the proposed key unchanged while changing certified code. A cached list of old canonical files also misses a symlink retarget when those old files remain unchanged. Reuse the real resolver and hash its complete resolved dependency graph, including resolution identities, relevant type imports, embedded-library identity, and the exact source snapshot consumed by compilation. See [supported imports](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/module_link.rs:712) and [canonical resolution](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/module_link.rs:870).

- **Compiler fingerprints do not provide the claimed guarantee.** Version/git/profile, `(mtime,len)`, and first/last-page hashes can all remain unchanged while compiler behavior changes. Make a full executable/content build identity mandatory and remove the weaker alternatives.

- **Tier B does not identify the actual compilation.** The implementation uses `opts.cc`, which need not be `clang`. Key the resolved compiler identity, complete compile recipe, effective target/CPU, and relevant SDK/header/environment inputs—or sanitize those inputs explicitly. A single `clang --version` string cannot cover this. See [compiler invocation and flags](/Users/ccheever/projects/ibex3/crates/ibex-aot/src/lib.rs:1091).

- **Hex filenames do not prevent symlink attacks or cache poisoning.** Existing cache roots, parents, and entries can be symlinks. A valid-looking poisoned Tier A payload bypasses certification; a poisoned object supplies native code. Define the cache as a private, owner-validated trusted directory, enforce safe file access and exclusive temporary creation, and prevent replacement between validation and linking. Validate schema/key/payload integrity. Checksums detect corruption; they do not authenticate data supplied by an untrusted writer. Recompute the first-party/native eligibility decision before accepting any cache result, preserving the existing [native provenance restriction](/Users/ccheever/projects/ibex3/crates/ibex-standalone/src/native_resolver.rs:159).

- **Atomic rename is only part of failure handling.** Specify unwritable/full caches, corrupt objects, concurrent publication, and cache-induced linker failure. Those should fall back to uncached compilation without masking genuine compiler errors. Use bounded compilation concurrency. The bit-identical final-binary promise also needs deterministic source paths and toolchain behavior, particularly with sanitizer source-location metadata; semantic parity and reproducible binaries should have distinct acceptance criteria.

The underlying performance premise is credible: certification/emission repeats across builds, and leaf compilation is serial. My read-only timing sample measured roughly **604 ms** for the no-emission build path, with **Myers certification alone around 548 ms**. That supports prioritizing Tier A. It does not establish how much of the remaining roughly 420 ms is parallelizable leaf compilation versus application compilation/linking.

**To reach READY:** specify complete keys, cache ownership/trust, race-safe publication/use, and fallback behavior. Add invalidation cases for `.ts` dependencies, symlink retargets, dirty compiler rebuilds, alternate compilers/SDKs, and first-party provenance changes. Measure Tier A, Tier B, and parallel compilation independently before committing to ≤250 ms.

I would order the work as: correct the benchmark and certification measurements; implement the smallest selective-AOT and GC-floor experiments; implement a properly specified certification cache; then revisit lazy shims, idle GC, and the narrowed prover work.

Verification used source inspection and existing release binaries. Direct, non-emitting certification reproduced **2/10 positive specimens accepted and 0/14 negative specimens accepted**. I did not rebuild or run the file-producing benchmark/full test suites.
