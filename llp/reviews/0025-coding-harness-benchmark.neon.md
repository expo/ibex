# Panel Review — LLP 0025 (Pass 1, Blind)

- **Seat:** Seat 1 (wt 1) — Neon (`agy -p --model gemini-4-neon-xhigh --effort xhigh --mode plan --sandbox`)
- **Date:** 2026-12-08
- **Target:** `llp/0025-coding-harness-benchmark.rfc.md`
- **Verbatim output:**

---

Here are five fundamental issues with LLP 0025, ordered most serious first.

---

### 1. The "shared `.ibx.ts` core" fairness contract (§2) benchmarks Bun on a crippled verification polyfill, not idiomatic Bun
*(Load-bearing assumption that does not hold)*

- **The issue:** §2 claims fairness by running the exact same `.ibx.ts` modules directly under `bun build --compile` "without translation" and labels `bun-aot` the *"idiomatic single-file baseline"*. In reality, executing raw `.ibx.ts` under Bun resolves `@ibex/prelude` to the JS runtime shim ([prelude_js.rs](file:///Users/ccheever/projects/ibex3/crates/ibex-ts/src/prelude_js.rs)), which:
  - executes `requires()`, `ensures()`, `invariant()`, and `forall()` **live at runtime inside hot loops** ([prelude_js.rs](file:///Users/ccheever/projects/ibex3/crates/ibex-ts/src/prelude_js.rs#L277-L327)),
  - invokes `Object.defineProperties(...)` on every `strSlice`/`bytes`/`asBytes` call ([prelude_js.rs](file:///Users/ccheever/projects/ibex3/crates/ibex-ts/src/prelude_js.rs#L330-L350), [L457-L460](file:///Users/ccheever/projects/ibex3/crates/ibex-ts/src/prelude_js.rs#L457-L460)),
  - re-encodes every literal key via `TextEncoder` on every `matchBytes` and `fmt` call ([prelude_js.rs](file:///Users/ccheever/projects/ibex3/crates/ibex-ts/src/prelude_js.rs#L805-L855)),
  - runs JS byte-by-byte loops in `writeBytes` and `String(v)` allocation in `writeI32Dec` ([prelude_js.rs](file:///Users/ccheever/projects/ibex3/crates/ibex-ts/src/prelude_js.rs#L710-L726)),
  - wraps `openStructView` in nested `Proxy` objects with regex property checks per index ([prelude_js.rs](file:///Users/ccheever/projects/ibex3/crates/ibex-ts/src/prelude_js.rs#L1080-L1096)), and
  - executes `export function*` state machines (`T4`, `LLP 0020.022`) as heap-allocating JS generators.

  Meanwhile, even `ibex-interp` does **not** run `@ibex/prelude` — [native_resolver.rs](file:///Users/ccheever/projects/ibex3/crates/ibex-standalone/src/native_resolver.rs#L225-L234) lowers `.ibx.ts` through `ibex_ts::emit_js` (`ContractMode::Boundary`), erasing loop invariants and lowering intrinsics to zero-shim JS. Even if you bypassed `@ibex/prelude` by feeding `ibex3c --ibx --emit-js` into Bun, forcing Bun onto manual zero-alloc flat-slab C-in-TS code is still not an *idiomatic* Bun baseline (which would use JSC/Bun built-ins like `Uint8Array.set`, `Buffer.indexOf`, `TextDecoder`, and native strings/regex).

- **Why it is fundamental:** It invalidates the headline `ibex-hybrid-128 vs bun-aot` speed and RSS numbers across `S1–S4`. Bun will appear artificially slow and allocation-heavy due to `ibex3`'s own verification shim rather than Bun/JSC performance, making the scorecard untrustworthy for engineering decisions or external comparison.

- **What to do instead:** Never execute unlowered `.ibx.ts` via `@ibex/prelude` in a performance arm. Split the Bun comparison into two explicit arms:
  1. `bun-aot-emitted`: compile `ibex3c --ibx --emit-js --contracts=erase` output under Bun for strict same-algorithm parity.
  2. `bun-aot-idiomatic`: plug clean, idiomatic TypeScript implementations of the five kernels (reusing the verified outputs of the Bun arm of `T1–T4` or hand-written idiomatic TS) behind the exact same `HostIO` interface and SHA-256 output parity check to measure the true product gap.

---

### 2. `S5` (`hook-sandbox`) + `evalSandboxed(code, ...)` contradicts `ibex-standalone`'s zero-compiler runtime and `RULES.md` / `NOT-DOING.md`
*(Constraint that breaks it / load-bearing assumption that does not hold)*

- **The issue:** §3.1 and §6.3 #3 propose exposing `evalSandboxed(code, inputJson, { fuel, maxHeapBytes })` in `ibex-standalone` so `S5` can execute user hook scripts in-process on `ibex3` (contrasted with subprocess spawning on `bun-aot`). However, neither `ibex-stub` ([ibex-stub.rs](file:///Users/ccheever/projects/ibex3/crates/ibex-standalone/src/bin/ibex-stub.rs#L1-L5): *"Zero parser or compiler linked (0 bytes of Oxc / ibex-compile)"*) nor `libibex_standalone_aot_rt.a` ([crates/ibex-standalone-aot-rt/Cargo.toml](file:///Users/ccheever/projects/ibex3/crates/ibex-standalone-aot-rt/Cargo.toml#L19-L23)) nor `ibex-vm` ([crates/ibex-vm/Cargo.toml](file:///Users/ccheever/projects/ibex3/crates/ibex-vm/Cargo.toml#L13-L25)) links `oxc` or `ibex-compile`.

- **Why it is fundamental:** This creates an unaddressed architectural dilemma:
  - If `evalSandboxed` accepts JS/TS source strings at runtime, it must link `oxc` + `ibex-compile` into standalone binaries — inflating binary size (undermining `ibex-hybrid-size` and the footprint metric), breaking `LLP 0019`'s zero-parser stub guarantee, and violating both [RULES.md](file:///Users/ccheever/projects/ibex3/rules/RULES.md#L58-L59) (*"Nothing is compiled, transpiled, or generated at runtime that could be built ahead of time"*) and [NOT-DOING.md](file:///Users/ccheever/projects/ibex3/rules/NOT-DOING.md#L28-L30) without the required scope trade.
  - If `evalSandboxed` only accepts precompiled `.ibc` bytecode, it cannot run user-authored JS/TS hook scripts (breaking the premise of coding-harness hooks), and comparing precompiled in-process `.ibc` against spawning a full `bun` process that parses JS turns `S5` into an apples-to-oranges stunt.

- **What to do instead:** Drop `evalSandboxed` from Phase 0 and decouple `S5` from `ibex-standalone`. Benchmark `ibex-vm`'s OCap + fuel containment directly on precompiled `.ibc` modules using the VM API that already exists (keeping 0 compiler bytes in standalone stubs). If runtime JS/TS `eval` in standalone binaries is actually wanted as a product capability, author a standalone RFC with an explicit `NOT-DOING.md` scope trade and an opt-in `--profile eval` so its binary-size cost is measured separately.

---

### 3. `S2` (`stream-tui`) cannot simultaneously test SSE backpressure, frame latency, and SHA-256 ANSI parity — and `ibex-standalone` lacks HTTP stream backpressure
*(Load-bearing assumption that does not hold)*

- **The issue:** §1 #2 motivates `S2` around measuring *streaming SSE backpressure* and incremental TUI frame latency (`p95`/`p99`), while §4 defines `S2` as 50,000 tokens dripped at 10,000 tok/s over loopback TCP with byte-for-byte SHA-256 parity of rendered ANSI output across all 4 arms. Three things break this design:
  1. `ibex-standalone` **does not implement HTTP streaming backpressure today**: `StandaloneStreamActions::on_pull` is a no-op ([net_ops.rs](file:///Users/ccheever/projects/ibex3/crates/ibex-standalone/src/host/net_ops.rs#L193-L201)), `run_fetch_task` eagerly pushes every hyper frame into an **unbounded** `std::sync::mpsc::channel()` ([net_ops.rs](file:///Users/ccheever/projects/ibex3/crates/ibex-standalone/src/host/net_ops.rs#L821-L845), [event_loop.rs](file:///Users/ccheever/projects/ibex3/crates/ibex-standalone/src/host/event_loop.rs#L100)), and `run_until_idle` drains the entire backlog eagerly ([host/mod.rs](file:///Users/ccheever/projects/ibex3/crates/ibex-standalone/src/host/mod.rs#L115-L120)).
  2. Dripping 50k tokens at 10k tok/s (~5 s wall time, ~50 KB/s) is orders of magnitude slower than either runtime can consume — it measures the mock server's sleep timer, never builds a queue, and therefore never exercises backpressure at all.
  3. Over live loopback TCP, chunk coalescing differs non-deterministically between Tokio/hyper (`ibex3`) and Bun's HTTP stack. If `screen_diff` renders incrementally as chunks arrive, different coalescing produces different intermediate ANSI diff streams and **fails SHA-256 parity** unless rendering is gated on deterministic event counts — at which point paced network timing adds only noise.

- **Why it is fundamental:** `S2` is the centerpiece interactive scenario, yet its pacing hides a real architectural gap in `net_ops` while its TCP-driven rendering conflicts with the RFC's own SHA-256 parity gate.

- **What to do instead:** Split `S2` into two clean tests:
  1. **Unpaced deterministic-cadence render (`S2a`):** Stream 50k tokens at full speed with deterministic event-counted frame flushes (e.g., render every N SSE events) to get reproducible `p50`/`p95`/`p99` frame CPU time, total CPU, and exact SHA-256 ANSI parity.
  2. **True backpressure stress (`S2b`, gated on wiring bounded-channel/`on_pull` flow control in `net_ops`):** Blast an unthrottled multi-megabyte SSE flood into a deliberately slow consumer (e.g., 5 ms/frame artificial sink delay) and assert bounded peak RSS.

---

### 4. The `T1–T5` quarterly `N = 3` Bun-vs-Ibex agent token-cost suite is underpowered and structurally confounded
*(Wrong approach)*

- **The issue:** §5 proposes running `N = 3` fresh agent sessions per task (`T1–T5`) on `ibex` vs `bun` quarterly (and around major `.ibx.ts` releases) using a pinned model to track authoring token cost and verifier retries.

- **Why it is fundamental:** Three confounders prevent this design from producing trustworthy longitudinal signal:
  1. **Statistical underpowering:** Agentic coding runs with compiler/verifier retries have heavy-tailed, often bimodal token distributions. The median of `N = 3` samples cannot reliably distinguish a real 20–30% `.ibx.ts` DX win from run-to-run noise.
  2. **Pretraining exposure & model deprecation:** Frontier models have massive pretraining exposure to TypeScript/Bun and near-zero exposure to `.ibx.ts` v0.20, and the `ibex` arm must spend input tokens reading `ibex3c --ibx --guide` ([guide.rs](file:///Users/ccheever/projects/ibex3/crates/ibex-ts/src/guide.rs#L297-L491)). A Bun-vs-Ibex token ratio therefore mostly measures pretraining familiarity + guide length, and quarterly baselines break whenever commercial providers retire or silently shift pinned model weights.
  3. **Asymmetric task specifications:** On `T1–T4`, the `ibex` arm must satisfy formal certification (`no-alloc`, `bounds-eliminated`, `no-trap`, `terminates`, `bit-exact`), whereas the `bun` arm only needs to pass black-box tests in GC'd TypeScript — measuring the cost of formal verification rather than an apples-to-apples authoring loop.

- **What to do instead:** Split DX evaluation into two higher-signal mechanisms:
  1. **Deterministic zero-LLM repair corpus (continuous / `$0`):** Freeze 20–30 real broken `.ibx.ts` drafts (collected once from initial agent attempts on `T1–T4`) and measure `--fix` auto-repair rate, `--verify --explain` repair-packet hit rate, and Farkas proof discharge rate on every milestone. That runs in seconds with zero variance and directly tests compiler DX improvements.
  2. **Same-day paired A/B agent evals (`old ibex3c` vs `new ibex3c`)** with `N >= 10` on smaller single-kernel tasks, triggered only when shipping a major `.ibx.ts` language/diagnostic change (eliminating model-drift confounding). Run Bun once as a static reference if desired, not quarterly.

---

### 5. Building a 3.2k-LOC interactive coding harness with live OpenAI/Anthropic dogfooding in-repo is unnecessary product accretion
*(Materially simpler design / scope tension with `RULES.md` & `NOT-DOING.md`)*

- **The issue:** Despite §3.3's scope fence, LLP 0025 commits ~3,200–4,500 LOC of application code (`cli/*`, `core/*`, `kernels/*`, `shims/*`) **plus** a live interactive OpenAI/Anthropic streaming CLI (`--live-url`, `--provider openai|anthropic`) **plus** loopback server, repo generator, and agent-eval harness inside `bench/coding-harness/`.

- **Why it is fundamental:** Every blind spot listed in §1 (4-tier hybrid integration, incremental TUI/SSE kernel latency, 200-turn SQLite + `spawn` + RSS drift, 10-process aggregate RSS) is exercised completely by the five `.ibx.ts` kernels, `HostIO`, and a thin headless driver — **none** of it requires CLI config parsing, slash commands (`/compact`, `/diff`, `/cost`), prompt templates, interactive raw-TTY UX, or live LLM provider adapters. Shipping a dogfoodable interactive terminal app inside `ibex3` directly fights [RULES.md](file:///Users/ccheever/projects/ibex3/rules/RULES.md#L5-L6) (*"stop this repository accreting apparatus faster than anyone can remove it"*) and [NOT-DOING.md](file:///Users/ccheever/projects/ibex3/rules/NOT-DOING.md#L7-L9): once humans dogfood it against real terminals and real APIs, it will demand ongoing fixes for non-benchmark issues (e.g., `ibex-standalone` does not even watch `SIGWINCH` for terminal resize in [event_loop.rs](file:///Users/ccheever/projects/ibex3/crates/ibex-standalone/src/host/event_loop.rs#L282-L291), and [net_ops.rs](file:///Users/ccheever/projects/ibex3/crates/ibex-standalone/src/host/net_ops.rs#L731-L819) buffers gzip-compressed HTTP responses to EOF before emitting byte 0, breaking real compressed SSE streams).

- **What to do instead:** Keep `bench/coding-harness/` strictly a **~600–800 LOC headless 4-tier replay harness** (the 5 kernels + `HostIO` + minimal turn/patch/SQLite/compaction loop + offline replay fixtures). If a real dogfoodable `ibx-code` terminal agent is wanted, build it in a separate consumer repository that pulls `ibex3` as a dependency so product churn stays out of the VM repo.
