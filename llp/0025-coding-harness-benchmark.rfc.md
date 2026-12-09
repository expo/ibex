# LLP 0025: Headless Coding-Harness Benchmark, Standalone Plumbing, and DX Scorecard (`ibex3` Hybrid vs Bun AOT)

**Type:** RFC
**Status:** Accepted (Revised after Pass 1 + Pass 2 blind 5-seat, 4-family panel reviews by Neon, Fable, Astra, Opus, and Grok — see `llp/reviews/0025-coding-harness-benchmark{,.p2}.{neon,fable,astra,opus,grok}.md`)
**Systems:** Standalone, IbexTS, AOT, VM, Benchmarks
**Author:** Charlie Cheever
**Implementer:** Antigravity / Charlie Cheever
**Date:** 2026-12-09
**Related:** LLP 0000, LLP 0001, LLP 0019, LLP 0019.001, LLP 0020.027, LLP 0021.005, LLP 0022, LLP 0024, `exact3` LLP 1211

---

## 1. Summary & Scope Boundary

`ibex3` already tracks synthetic `.ibx.ts` kernels (Tier 1), 21 canonical JS workloads vs Hermes and Bun AOT (Tier 2), and 10 bundled JS apps (Tier 3; see [LLP 0024](./0024-closing-the-bun-aot-gap.research.md)). Those tiers leave **four unmeasured gaps** for real developer tools:

1. **Whole-stack hybrid packaging:** Rust host I/O (`ibex-standalone`) + certified native C11 `.ibx.ts` leaves (`LLP 0020.027`) + selective AOT TypeScript (`ibex-aot`) + interpreted cold TypeScript (`.ibc`) linked and exercised together in one single-file executable.
2. **Sustained streaming & session stability:** True pull-driven HTTP/SSE backpressure (including incremental `Content-Encoding: gzip` SSE), multi-file repo search + diff/patch + async `spawn` + 200-turn `node:sqlite` persistence/resume, and long-session memory drift.
3. **Multi-tab physical memory scaling (`N=1` vs `N=10`):** Incremental per-session physical memory measured via OS-appropriate accounting (`phys_footprint` on macOS, `PSS` on Linux) rather than double-counting shared pages in summed RSS.
4. **`.ibx.ts` authoring & verifier DX:** Measuring whether compiler/diagnostic changes reduce false rejections and improve repair accuracy without loosening verifier soundness.

### Clean Split & Governance

- **`ibex3` (`bench/coding-harness/`, ~700–900 LOC headless core):** Owns Phase 0 standalone plumbing, the 3 non-UI coding-agent kernels (`sse_frame`, `myers_diff`, `fuzzy_rank`) in **both** `.ibx.ts` and hand-written idiomatic TypeScript, the 5-arm headless engine benchmark (`S1`, `S2a`, `S2b`, `S3`, `S4`), and the `$0` frozen DX replay corpus + held-out live-agent A/B specs. No JS TUI is built in `ibex3` (respecting [LLP 0019.001](./0019.001-standalone-tui-and-embedded-host.rfc.md)).
- **Interactive Product-Stack Reality Check (Phase 2, descriptive only):** Rather than duplicating `exact3`'s existing shipping coding harness (`exact3/apps/unbridled`, `ub`) or breaching `exact3/rules/DEFERRED.md`, an optional external PTY driver (`bench/coding-harness/compare-interactive.mjs`) can pit the shipping `ub` binary directly against an idiomatic **Bun AOT + React/Ink** TUI binary from **outside both processes** via one runner-owned PTY + external `vt100` observer (measuring cold launch, time-to-first-paint, last-byte-to-quiescent, CPU time, binary size, and `N=1`/`N=10` memory with parity checked on patched files and canonical transcripts). Engine-vs-engine attribution rests strictly on the 5 headless arms.
- **Measure-only & zero runtime compiler:** Strictly non-blocking (`rules/RULES.md` keeps blocking checks capped at 5; Hermes `<= 1.0×` stays the binding bar). `ibex-standalone` retains **0 bytes** of Oxc / `ibex-compile` (no runtime `eval` or `S5` sandbox hook).

---

## 2. Fairness Contract & Five Isolated Headless Arms

Executing raw `.ibx.ts` under Bun resolves `@ibex/prelude` (`prelude_js.rs`), which runs `requires`/`invariant`/`ensures` live in hot loops and allocates slice wrappers, whereas `ibex-interp` lowers `.ibx.ts` through `ibex_ts::emit_js` (`ContractMode::Boundary`). Furthermore, `--aot-text-budget-kb 0` fail-closes in `ibex-aot/src/select.rs` when helper `.text` exceeds 0 KiB and cannot build a leaves-only arm.

### 2.1 Zero-Prelude Rule & Dual Kernel Implementations

- **Never execute `@ibex/prelude` in any performance arm.**
- Each non-UI kernel (`sse_frame`, `myers_diff`, `fuzzy_rank`) has **two clean implementations** behind the exact same typed interface and SHA-256 black-box parity suite:
  1. `kernels/*.ibx.ts` — certified `.ibx.ts` implementation (linked as native C11 SEAM v3 leaves in `ibex-leaves` / `ibex-hybrid-128`, or emitted to zero-runtime JS via `ibex3c --ibx --target js --contracts=boundary` in `ibex-interp` and `bun-aot-emitted`).
  2. `kernels-idiomatic/*.ts` — clean, hand-written **idiomatic TypeScript** using native JS/Bun idioms (`Uint8Array.set`, `Buffer.indexOf`, `TextDecoder`, strings/maps) for the headline `bun-aot-idiomatic` arm.

### 2.2 Five Isolated Headless Arms

| Arm | Build Command & Kernels | What It Isolates |
|---|---|---|
| `bun-aot-idiomatic` | `bun build --compile` + `kernels-idiomatic/*.ts` + `io-bun.ts` | **Headline idiomatic Bun AOT baseline** (no `.ibx.ts` dialect handicap) |
| `bun-aot-emitted` | `bun build --compile` + `ibex3c --ibx --target js --contracts=boundary` + `io-bun.ts` | Strict same-algorithm engine parity (identical lowered JS on JSC vs `ibex3`) |
| `ibex-interp` | `ibex build --profile sqlite` (`emit_js`, interpreter only) + `io-ibex.ts` | Pure `ibex3` interpreter + Rust host baseline |
| `ibex-leaves` | `ibex build --aot --aot-leaves-only --profile sqlite` (C11 `.ibx.ts` leaves + 0 JS AOT functions) | **Exact marginal delta of `.ibx.ts` native C11 leaves alone** |
| `ibex-hybrid-128` | `ibex build --aot --profile sqlite --aot-select <auto\|prof> --aot-text-budget-kb 128` | **Exact marginal delta of 128 KiB selective JS AOT on top of `.ibx.ts` leaves** |

---

## 3. Lean Headless Core Architecture (`bench/coding-harness/`, ~700–900 LOC)

### 3.1 Symmetrical `HostIO` Shim (`shims/io-ibex.ts`, `shims/io-bun.ts`, ~120 LOC each)
- `fetchStream(req, signal) -> AsyncIterable<Uint8Array>` (pull-driven wire-streaming HTTP/1.1 + streaming gzip + `AbortSignal`)
- `spawn(cmd, args, opts, signal) -> { stdout, stderr, exitCode, kill() }`
- `fs`: `readFile`, `writeFile`, `stat`, `readdirRecursive`
- `openDb(path)`: `DatabaseSync`-compatible `exec` / `prepare` / `run` / `all` / `close`
- `hrtimeNs()`, `writeOut(bytes)`

**Anti-cheating rule:** All application logic (SSE framing, Myers diffing, fuzzy scoring, patch application, permission matching, transcript compaction) lives in the shared core or paired kernels — never in custom per-app Rust or N-API/C addons.

### 3.2 Shared Modules (~700–900 LOC total; every file `< 1,500` lines)
- **Three paired non-UI kernels** (`kernels/*.ibx.ts` + `kernels-idiomatic/*.ts`):
  1. `sse_frame` (~160 LOC): Streaming SSE line/event framer over chunked `Uint8Array` input across arbitrary chunk boundaries.
  2. `myers_diff` (~220 LOC): Line-indexed Myers diff + unified hunk range emitter.
  3. `fuzzy_rank` (~160 LOC): Case-folded subsequence + boundary-bonus fuzzy path scorer & match-index extractor.
- **Headless session driver (`core/`, ~300 LOC):** Agent turn loop, unified patch applier, tool dispatcher (`read`, `edit`, `write`, `search`, `bash`), glob permission evaluator, 200-turn SQLite session store + compaction.

---

## 4. Deterministic Offline Replay Suite (`S1–S4`)

A local loopback mock LLM server (`127.0.0.1:0`) replays recorded SSE byte streams deterministically (plain and streaming `Content-Encoding: gzip`). Every arm is verified via SHA-256 over canonical logical outputs (patched files, canonical SQLite transcript, and parsed SSE event digests) before recording timings.

| ID | Scenario | Workload & Fixture | Headline Metrics |
|---|---|---|---|
| **S1** | `boot-cli` (Cold One-Shot) | Spawn binary → parse config → 1-turn SSE response + 1 `read` tool call → print → exit (10 samples) | Median cold wall ms, cold peak memory |
| **S2a** | `stream-throughput` (Unpaced Deterministic Cadence) | Replay 50,000 SSE tokens (prose, code fences, unified diffs) at full speed with deterministic event-counted checkpoints | `p50`/`p95`/`p99` batch CPU ms, total CPU ms, SHA-256 event digest parity |
| **S2b** | `stream-backpressure` (Flat-Peak Flow Control) | Stream **two lengths — 64 MiB and 128 MiB** — of unthrottled SSE (plain + gzip) into a discarding slow consumer (`5 ms` delay per chunk) | Peak memory at 64 MiB vs 128 MiB — **must stay flat** (proving bounded queue; today's unbounded `mpsc` fails this check as the W1 seeded mutation!) |
| **S3** | `repo-session` (Sustained Multi-Turn) | Deterministic 5,000-file synthetic repo in `tmpdir`: 20 fuzzy-find queries, 50 multi-hunk unified diffs + patch applies, 10 `bash` calls, 200-turn SQLite persistence + compaction, close & cold-resume | Total wall ms, per-phase ms (`fuzzy` / `diff` / `sqlite` / `resume`), memory drift turn 10 → turn 200 (MiB) |
| **S4** | `fleet-1-vs-10` (Single & Multi-Tab Memory Scaling) | Measure **`N = 1`** and **`N = 10`** concurrent instances (5 idle + 5 streaming S2a for 5 s) | **OS-specific primary metric:** macOS `phys_footprint` (`footprint` — dirty/private charged memory) or Linux `PSS` (`/proc/<pid>/smaps_rollup` — proportional resident memory), reporting both `N=1`, `N=10`, and incremental per-tab delta `(mem_10 - mem_1) / 9`; raw RSS secondary |

---

## 5. `.ibx.ts` Authoring & Verifier DX Evaluation

### 5.1 Primary Continuous DX Ratchet: Soundness-Partitioned Frozen Repair Corpus (`$0`, Zero Variance)
Under `bench/coding-harness/dx-corpus/`, freeze 20–30 real `.ibx.ts` drafts strictly partitioned into **two labeled sets** with opposite soundness polarities:
1. **`valid-rejected/` (false rejections — semantically sound drafts rejected due to prover/subset limits):** Tracks monotonic `% verified clean` and Farkas discharge rate (`proved / (proved + residual)`).
2. **`invalid-must-reject/` (true defects — real bounds bugs, missing preconditions, or contract violations):** **Hard-gated at `0%` verified clean** (soundness invariant — a looser verifier fails immediately!), while tracking `% auto-repaired in 1 step by --fix-dry-run` and `% actionable diagnostic repair packet` via `ibex3c --ibx --diagnostics-json`.

### 5.2 Secondary Live-Agent Token-Cost Eval (Held-Out Set, On-Demand Same-Day Paired A/B)
- Maintain **3 separate held-out kernel specs** under `bench/coding-harness/dx-heldout/` (e.g., UTF-8/JSON token scanner, glob matcher, RLE/varint frame codec — **never mined into `dx-corpus/`**) to eliminate in-sample overfitting.
- Run on demand around major `.ibx.ts` language/verifier releases as a **same-day paired A/B (`old ibex3c` vs `new ibex3c`, plus optional same-window `bun-idiomatic` ratio control)** with **`N >= 10` per cell**, reporting full p25/median/p75 distributions of tokens, `ibx_subset_or_verifier_retries` from `--diagnostics-json`, pass rate, and resulting kernel speed.

---

## 6. Phase 0: Concrete `ibex-standalone` Plumbing

1. **Real `--aot-leaves-only` and selective-AOT flags in `ibex build --aot` (`crates/ibex-standalone/src/bin/ibex.rs`, `ibex_support/helpers.rs`):**
   - Forward `--aot-select <auto|cpuprofile>`, `--aot-text-budget-kb <N>`, and `--aot-feedback <pgo>` into `ibex build --aot`.
   - Add explicit **`--aot-leaves-only`**: links certified native C11 `.ibx.ts` leaves (SEAM ABI v3) into the standalone binary with **0 JS functions AOT-compiled** (`compile_mask` all-false, skipping per-module JS AOT codegen completely), giving an exact, unconfounded `ibex-leaves` arm.
2. **Pull-driven HTTP streaming backpressure & incremental streaming gzip (`crates/ibex-standalone/src/host/net_ops.rs`):**
   - Replace the unbounded channel + no-op `StandaloneStreamActions::on_pull` with bounded pull-driven flow control (Tokio pauses reading hyper body frames once `K` chunks are buffered until `on_pull` signals JS demand).
   - Replace buffer-to-EOF `GzDecoder`/`ZlibDecoder` on streaming `fetch()` responses with incremental chunk-by-chunk decompression so `Content-Encoding: gzip` SSE yields frame 0 immediately without waiting for EOF.
   - Verify with unit/integration tests proving incremental gzip chunk delivery AND flat memory across two stream lengths (`S2b` W1 test).
3. **Combined standalone integration test:**
   - Verify `ibex build --aot --aot-leaves-only --profile sqlite` and `ibex build --aot --aot-select auto --aot-text-budget-kb 128 --profile sqlite` cleanly link `net` (streaming + gzip + `AbortSignal`), `sqlite`, `spawn`, and SEAM v3 `.ibx.ts` C11 leaves in one binary and pass under `IBEX_GC_STRESS=1`.

---

## 7. Phased Rollout Plan

1. **Phase 0 (`ibex-standalone` plumbing) — Done:** Implemented `--aot-leaves-only` + selective-AOT flag forwarding in `ibex build --aot`, macOS `CoreFoundation`/`Security` framework linking for `+net` standalone AOT binaries, bounded pull-driven `StreamPullGate` backpressure + incremental streaming `StreamingDecoder` gzip/deflate in `net_ops.rs`, and `crates/ibex-standalone/tests/llp0025_phase0.rs`.
2. **Phase 1 (`bench/coding-harness/` headless core, `S1–S4` runner, and `dx-corpus/`) — Done:** Implemented the 3 certified `.ibx.ts` + idiomatic TS kernel pairs (`sse_frame`, `myers_diff`, `fuzzy_rank`, 100% bit-exact parity), symmetrical `HostIO` shims, shared headless driver, loopback mock SSE server, 5k-file repo fixture, 5-arm `S1–S4` runner (`run-bench.mjs`), soundness-partitioned `$0` DX corpus (`dx-corpus/` + `dx-score.mjs`), and 3 frozen held-out specs (`dx-heldout/`).
3. **Phase 2 (Optional interactive product-stack reality check) — Future:** External PTY driver (`compare-interactive.mjs`) comparing shipping `exact3/apps/unbridled` (`ub`) vs `bench/coding-harness/bun-tui/` (idiomatic Bun AOT + React/Ink).

---

## 8. Initial 5-Arm Baseline & DX Scorecard (`darwin/arm64`, `179a7af`, Bun `1.4.2`)

Captured in [`bench/coding-harness/history/2026-12-09-179a7af.json`](../bench/coding-harness/history/2026-12-09-179a7af.json) and [`bench/coding-harness/history/dx-2026-12-09.json`](../bench/coding-harness/history/dx-2026-12-09.json) with **100% SHA-256 bit-exact parity across all 5 arms**:

| Arm | Size | S1 Cold | S2a 50k SSE CPU (`p50`/`p99`) | S2b Plain 64/128 MiB | S2b Gzip 64/128 MiB | S3 Total (5k repo + 200 turns) | S3 Drift | S4 `N=1` / `N=10` (`phys_footprint`) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `bun-aot-idiomatic` | 59.36 MiB | 26.5 ms | 8.6 ms (`0.026`/`0.170`) | 25.9 / 20.2 MiB | 70.5 / 57.2 MiB | 72.5 ms | +0.23 MiB | 15.8 / 137.8 MiB (`+13.6M/tab`) |
| `bun-aot-emitted` | 59.38 MiB | 18.8 ms | 8.8 ms (`0.030`/`0.212`) | 22.2 / 25.0 MiB | 74.5 / 58.7 MiB | 60.8 ms | +0.20 MiB | 12.4 / 114.5 MiB (`+11.3M/tab`) |
| `ibex-interp` | 6.39 MiB | 16.2 ms | 76.6 ms (`0.383`/`0.564`) | 11.6 / 11.5 MiB | 11.6 / 11.5 MiB | 137.3 ms | +0.09 MiB | 12.0 / 114.0 MiB (`+11.3M/tab`) |
| **`ibex-leaves`** | **7.17 MiB** | **14.7 ms** | **3.6 ms (`0.017`/`0.039`)** | **10.9 / 11.0 MiB** | **11.3 / 11.5 MiB** | **47.6 ms** | **+0.13 MiB** | **12.0 / 115.6 MiB (`+11.5M/tab`)** |
| `ibex-hybrid-128` | 7.31 MiB | 12.7 ms | 4.4 ms (`0.020`/`0.047`) | 11.5 / 11.3 MiB | 11.3 / 11.6 MiB | 67.5 ms | +0.23 MiB | 12.3 / 116.3 MiB (`+11.6M/tab`) |

**Key findings from the initial baseline:**
- `ibex-leaves` (Rust host + certified C11 `.ibx.ts` leaves + 0 JS AOT functions) outperforms `bun-aot-idiomatic` across binary size (`8.3×` smaller), cold launch (`1.8×` faster), SSE streaming CPU (`2.4×` faster, `4.3×` lower `p99`), gzip streaming memory (`5–6×` lower, flat `1.00–1.02×` across `64→128 MiB`), and S3 multi-turn session wall time (`1.5×` faster across all 5 sub-phases).
- Isolating `ibex-leaves` vs `ibex-hybrid-128` immediately surfaced an actionable finding: `--aot-select auto --aot-text-budget-kb 128` currently adds `~10.6 s` compile time and regresses leaf-dominated JS glue (`47.6 → 67.5 ms` on S3), whereas `--aot-leaves-only` compiles in `1.0 s` and runs faster.
- `S4` `phys_footprint` scaling (`+11.5 MiB/tab` on `ibex-leaves` vs `+13.6 MiB/tab` on `bun-aot-idiomatic`, despite `2.6×` lower raw RSS `184.5 vs 473.0 MiB`) identifies per-instance dirty runtime memory (`~6 MiB` delta from cold boot to steady-state) as a concrete future optimization target.
- **`$0` DX Scorecard (`1.1 s`):** Soundness gate **PASS (`0/14` false accepts** on `invalid-must-reject/`, `100%` actionable); `valid-rejected/` at `2/10` (`20%`) clean, `66.7%` Farkas discharge (`58/87`), `100%` actionable, `1/8` 1-step `--fix-dry-run` certified repair.
