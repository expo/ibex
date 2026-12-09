# Panel Review — LLP 0025 (Pass 1, Blind)

- **Seat:** Seat 2 (wt 2) — Fable (`claude -p --model fable --effort xhigh`)
- **Date:** 2026-12-08
- **Target:** `llp/0025-coding-harness-benchmark.rfc.md`
- **Verbatim output:**

---

**Verdict: not ready as designed.** Phase 0 and a much smaller benchmark are worth doing; the full harness has five fundamental problems, most serious first. I checked each against the tree by reading only; I ran no builds or benchmarks.

### 1. The "one shared core" premise is false, so the headline result is set by a parameter the author chooses

- **Bun cannot execute `.ibx.ts`.** Kernels call prelude intrinsics (`u32(…)`, `bytes(…)`, `strContainsAsciiFold`, `@ibex/std/*`) and rely on exact-or-trap integers. LLP 0020.027 §1 says passing one through as ordinary TS fails to resolve the prelude.
- **The Bun arm therefore runs `ibex3c --target js` output.** `bench/ibx-bench.mjs:10-11` already separates that arm (`ibex-ts-bun`) from hand-written TS (`bun`). It is not an "idiomatic baseline".
- **The sign flips on exactly this axis.** In LLP 0024, ibex wins 1.73× on ibx-dialect kernels (Tier 1), while Bun wins exec 215 ms vs 404–430 ms on idiomatic apps (Tier 3). How much logic §3.2 assigns to `.ibx.ts` decides who wins.
- **The ibex arms don't isolate either.** `ibex-interp` to `ibex-hybrid-128` changes native leaves and selective AOT together. On the nearest existing analogue, `async-sse-pipeline`, AOT was slower (16.1 ms interp, 21.4 ms `auto@128`).

**Instead:** label the shared-source arm as engine parity. Add a `bun-idiomatic` arm with free-form TS kernels behind the same interface and black-box tests; the Bun-arm outputs of T1–T4 supply these for free. Add a leaves-only ibex arm. The headline is hybrid vs `bun-idiomatic`.

### 2. The harness benchmarks the TUI architecture LLP 0019.001 rejected

- **The settled direction is the opposite.** LLP 0019.001 (Active, 5/5 panel) §1 says "Do not rebuild Ink/Yoga in JS inside `ibex-standalone`". Layout, diffed ANSI painting and markdown styling come from native `exact-terminal`, and §2 names "streaming AI coding harnesses" as a target app.
- **LLP 0025 puts those in TS.** Layout is in `core/tui.ts`, screen diffing and markdown scanning are in `.ibx.ts`, and the anti-cheating rule forbids the native substrate.
- **Why it is fundamental:** the motivation is "shipping real developer tools", but S2's frame-latency headline measures code the shipping stack would not contain.

**Instead:** pick one. As an engine benchmark, drop the TUI layer and the product framing and render to a byte sink. As a product benchmark, it belongs beside `exact-tui-stub` in exact3, with each side built idiomatically.

### 3. The numbers that matter don't need a 3.2k LOC app

- **S2 is not user-visible.** 10,000 tok/s is roughly 50–100× a real model stream (my estimate). At real rates, frame cost should be far under a 16 ms frame on either runtime.
- **Boot, size and RSS are already measured.** LLP 0024 has boot-empty RSS at 3.5 vs 9.1 MiB, Tier 3 average RSS at 12.2 vs 43.0 MiB, and binaries at about 3 vs 59 MiB. A minimal app with no dependency mass will mostly restate these in S4.
- **The motivating figure is unsupported.** Nothing in the repo measures "10 × 150+ MiB" for Bun.
- **Two blind spots don't need the app.** Blind spot 1 is a correctness question that Phase 0's smoke test answers. Blind spot 4 is answered by T1–T5, which §5 already decouples from the app.
- **No decision is named.** The RFC states no target or bar its numbers would change; LLP 0024 had explicit ones.

**Instead:** do Phase 0, then add one headless session-replay workload (SSE, framing, diff, patch, SQLite; no TUI, no live mode) to the existing Tier 3 runner. Build the full harness only if a named question stays open.

### 4. T1–T5 at N=3 cannot resolve the effect it exists to detect

- **Prior runs show the noise.** In `bench/go-vs-ibx/results-authoring.json` (N=1; I read the first three kernels), the ibx/Go total-token ratio is 0.74×, 3.26× and 0.32×. A 20% DX improvement is invisible in a median of three.
- **The cross-stack delta is confounded.** Bun is in the model's training data; `.ibx.ts` is learned from the guide in context (4–7 doc queries for ibx vs 0 for Go in those runs).
- **The time series is fragile.** A pinned model will be retired during a quarterly series, and reference solutions for T1–T4 sit in the same repo.

**Instead:** track ibex-only, deterministic metrics. Replay a frozen corpus of previously rejected programs through `ibex3c --ibx --diagnostics-json` and count how many now verify. Use live agents only as same-day before/after A/B around a specific DX release, at N≥10 per cell, reporting distributions.

### 5. The scope trade is unmade, and S5 needs runtime compilation

- **The required trade line is missing.** The binding bar is ≤1.0× Hermes. This RFC makes Bun product parity a tracked scorecard and adds three standalone features in Phase 0, without naming what comes off. Every scorecard loss will pull in more host surface.
- **`evalSandboxed(code, …)` compiles source at runtime.** `ibex-stub.rs:3` documents the stub as linking no parser or compiler, and LLP 0019 measured Oxc plus `ibex-compile` at +878 KiB. It also runs into the RULES "nothing compiled at runtime" check and the NOT-DOING `eval` item.
- **S5 is a showcase, not a measurement.** It compares in-process against subprocess by construction.

**Instead:** write the trade into `rules/NOT-DOING.md` in the same change, or declare the benchmark measure-only, with gaps recorded as N/A. Cut S5 and `evalSandboxed`, or embed hooks as prebuilt `.ibc`.
