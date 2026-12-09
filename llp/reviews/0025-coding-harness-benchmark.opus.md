# Panel Review — LLP 0025 (Pass 1, Blind)

- **Seat:** Seat 4 (wt 4) — Opus (`claude -p --model opus --effort xhigh`)
- **Date:** 2026-12-08
- **Target:** `llp/0025-coding-harness-benchmark.rfc.md`
- **Verbatim output:**

---

I found five fundamental issues. Two of them (1 and 3) I confirmed in the code.

### 1. The Bun arm does not run "the same code without translation". It runs a slowed-down version.
**Issue.** §2 depends on the claim that every `.ibx.ts` module is valid TypeScript that Bun runs directly. It is, but only through the `@ibex/prelude` JS shim. That shim does all its checks at runtime:
- `requires`, `invariant` and `ensures` evaluate their conditions on every call (`crates/ibex-ts/src/prelude_js.rs:277-295`).
- `i32()` and `u32()` do finite-and-range checks.
- `writeBytes` is a bounds-checked loop that copies one element at a time (`prelude_js.rs:710`).

On the ibex side these checks are proved at compile time and removed. So `bun-aot` measures ibex-dialect code with runtime checks on JSC, not an "idiomatic baseline". The repo already knows this: `bench/ibx-bench.mjs:10-11` keeps `ibex-ts-bun` (the ibex-ts `--target js` output) separate from `bun` (hand-written TS) for exactly this reason. There is a second mismatch. T1–T4 compare against agent-written idiomatic TS, while S1–S5 compare against the slowed-down kernels, so the two "speedup vs Bun" numbers mean different things.

**Why it's fundamental.** The headline comparison (`ibex-hybrid-128` vs `bun-aot`) would favour ibex on every kernel-heavy scenario (S2, S3). An outside reader could not trust it.

**Instead.**
- Keep the shared `HostIO` and application core, but give each of the five kernels two implementations with the same signature: the `.ibx.ts` one, and a hand-written idiomatic TS one for Bun.
- Gate the pair with the existing SHA-256 parity check.
- Those idiomatic versions are exactly the T1–T4 reference solutions, so the work is shared.
- Optionally keep a third arm, `bun-ibxsrc`, so the cost of the shim is reported rather than hidden.

### 2. T1–T5 cannot answer the questions it is meant to answer.
**Issue.** N = 3 sessions per stack, a pinned model, and a quarterly cadence give a longitudinal series that isn't comparable over time:
- Agent token counts are heavy-tailed, so with N = 3 only differences of roughly 2× would show up. That defeats the stated "before/after verifier release" use.
- A model pinned today will be retired within the series' lifetime, so absolute token numbers will jump for reasons unrelated to ibex.

**Why it's fundamental.** The DX scorecard is one of the four stated blind spots. As designed, it will produce numbers that look like trends but are noise and model churn.

**Instead.**
- **Report only ratios.** Treat the Bun arm as the control and report ibex/Bun ratios for the same model, run in the same window. Re-establish the baseline whenever the model changes.
- **Size N from a pilot.** Measure the variance first, then choose N.
- **Measure verifier releases with a free replay.** Freeze a corpus of real failing agent drafts and replay it through each new verifier and diagnostics release. Count how many diagnostics lead to a one-step fix. This extends the existing deterministic `crates/ibex-ts/src/agent_dx_tests.rs` and costs nothing. Keep live agent runs for occasional confirmation.

### 3. S5's `evalSandboxed` changes the binary the other scenarios measure, and S5 is a showcase rather than a benchmark.
**Issue.** The packaged stub links no parser or compiler (`crates/ibex-standalone/src/bin/ibex-stub.rs:3`). Running hook source at runtime needs LLP 0003 §4's `feature = "eval"`, which links Oxc and `ibex-compile` into the stub. Prerequisite #3 calls this a "minimal host hook" but leaves that out. It also pushes against the NOT-DOING line on runtime `eval`.

The comparison is in-process OCap on ibex versus a subprocess on Bun. That compares two architectures picked by the RFC, not two runtimes. It is also not how real coding-agent hooks work: those are shell commands.

**Why it's fundamental.**
- If the eval-enabled stub is used for every scenario, S1/S4 binary size and RSS get worse.
- If it isn't, S5 measures a different binary from S1–S4.
- Either way, the comparison result is decided by the design choice, not by measurement.

**Instead.** Drop S5 and `evalSandboxed` from this RFC. If in-process hooks are wanted, compile them to `.ibc` at config/build time and load them into a fuel-limited child realm (the existing fuel, heap and realm-template code), with no compiler in the stub. Propose that separately, as a capability with its own NOT-DOING trade, not as a benchmark prerequisite.

### 4. S2/S4 require byte-identical output and real-time frame latency, and these conflict.
**Issue.** Real TUIs batch rendering on a timer. If `ibx-code` does that, a slower arm folds more tokens into each frame. It then emits fewer frames and fewer ANSI bytes, which makes it look better on "ANSI output bytes" and total CPU, and SHA-256 parity of the ANSI stream fails by construction. If it renders on logical ticks instead, parity holds, but "p99 frame ms at 10k tok/s" no longer measures interactive latency.

**Why it's fundamental.** This is the core of blind spot #2. The RFC currently requires both properties and can't get both.

**Instead.**
- Add a virtual clock to `HostIO`, so frame boundaries are deterministic and the ANSI stream can be compared byte for byte.
- Report per-frame CPU cost (from tick to completed write) as the latency metric.
- For S4's real-clock contention run, check parity on the final screen state only.

### 5. Most headline numbers don't need a 3.2k-LOC harness, and the motivating gap won't appear in it.
**Issue.**
- **S1 and S4 mostly measure runtime overhead.** S1 cold boot and S4 aggregate RSS are dominated by each runtime's baseline cost, which LLP 0021.005's boot/RSS lanes already track.
- **The 150 MiB figure comes from app weight.** The "10 × 150+ MiB" in §1 reflects what real agents load (React/Ink, SDKs, multi-MB bundles), which §3.3's scope fence explicitly excludes. A 3.2k-LOC app on Bun will most likely land at tens of MiB, so S4 cannot reproduce the motivating 10× gap.
- **The harness drifts toward a product.** Raw-TTY TUI, two live provider adapters, an in-process sandbox, and selective AOT for standalone builds go well beyond the "minimal Tier 1 CLI subset" LLP 0019 carved out. The RFC names no NOT-DOING trade for that. Counting the driver, mock server, repo generator and task packages, the real maintained size is likely more than 5k LOC.

**Why it's fundamental.** Most of the cost buys metrics that already exist, and the one comparison used to justify the work won't show up.

**Instead.** Build only what is new:
- The five kernels, added to the existing `ibx-bench` tier together with their idiomatic Bun counterparts (see #1).
- The Phase 0 combined-subsystem link test.
- One small replay app for the parts nothing measures today: streaming backpressure and RSS drift over 200 turns.

Also, either restate §1's memory claim as a runtime-baseline comparison or drop it. If live mode stays (the author has settled it), add the NOT-DOING line that pays for it.
