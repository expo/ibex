# Panel Review — LLP 0025 + exact3 LLP 1226 (Pass 2, Blind)

- **Seat:** Seat 2 (wt 2) — Fable (`claude -p --model fable --effort xhigh`)
- **Date:** 2026-12-08
- **Target:** `ibex3/llp/0025-coding-harness-benchmark.rfc.md` + `exact3/llp/1226-interactive-coding-harness-tui-host.rfc.md`
- **Verbatim output:**

---

**Verdict: NOT READY.** Four of the five issues are in LLP 1226 or the seam; LLP 0025's headless half is close.

I checked claims against the exact3 tree on `feat/unbridled-main`. I could not read the ibex3 checkout (outside this session's allowed directories), so statements about `ibex-standalone` internals rest on the RFC text alone.

### 1. LLP 1226 solves a problem the tree has already solved, in the opposite architecture

- **Issue:** `apps/unbridled` (`ub`, HEAD `40471bcde`, not yet on `main`) is already a live, dogfoodable coding-agent harness on `exact-terminal` + `terminal.contract` + stateless `ibex3`. It has a Rust agent loop, SSE streaming, a `bash` tool, transcript persistence, a headless `-p` mode, a pluggable `LlmBackend` for offline tests, and a gate unit. LLP 1226 never mentions it and proposes turning the 852-line `apps/harness` fixture into the same product with the agent core in TypeScript.
- **Why fundamental:** The tree ends up with two coding harnesses, and the one built for the benchmark is not the one anyone uses. LLP 0025's "real shipping interactive TUI stack" arm is then a fixture built to contain the thing being measured.
- **Instead:** Make the product arm `ub` as it ships, driven by a replay backend, and report it as product reality with no attribution claim. Let the hybrid claims rest on the headless arms. Reopen the embedded host only when a product needs long-lived TypeScript that the Rust core cannot provide.

### 2. LLP 1226 reverses binding decisions without amending them, and has no fault story

- **Issue:** Three binding texts conflict with it, and it neither amends LLP 1211 nor records a trade or waiver:
  - LLP 1211 guardrail 3 (`llp/1211-terminal-host-and-tui-apps.rfc.md:42`) and property `1211/native-call-door-and-stateless-ibex` require strictly stateless `ibex3` and no authoritative state in a VM heap.
  - `rules/DEFERRED.md` says "SQLite in an app … No app links it."
  - LLP 1211 also holds to one JS carrier and one computation door. `ibex-standalone` would be a second JS host beside `js/ibex`, with its own HTTP, persistence and containment profile (P11).
- **Why fundamental:** LLP 1211 chose statelessness so a `MemoryLimitExceeded` or `TurnTimeout` never loses user state. LLP 1226 puts the transcript, SQLite handle, live streams and child processes in one long-lived realm and says nothing about what the user loses when it faults at turn 150.
- **Instead:** If the embedded host survives issue 1, keep authority outside the realm: the store is the truth and the realm is rebuildable from it. Make "kill the realm mid-turn, then resume" a property with a seeded test. Amend LLP 1211 in the same change and record the waiver. Check whether the existing stateful paths (`js/ibex/src/actor.rs`, `carrier.rs`, `turn_host.rs`) suffice before adding a second host.

### 3. The seam LLP 1226 depends on is not in LLP 0025 Phase 0

- **Issue:** Phase 0 plumbs the `ibex build` CLI: flags in `src/bin/ibex.rs` and a link test of its single-file output. LLP 1226 instead needs `ibex-standalone` as a library inside a cargo build:
  - an embed API with a host-owned thread, intents in, projections out, and a wake;
  - a `build.rs` path that turns `.ibx.ts` into verified C11 and links the leaves plus AOT objects.
- **Why fundamental:** Nobody owns that deliverable, and exact3 pins only `ibex-bc`, `-compile`, `-heap`, `-seam`, `-value` and `-vm` (`Cargo.toml:312-317`). The shared kernels and vectors also have no home: they live under `ibex3/bench/`, which a cargo git pin cannot reach. They would be copied and drift, and whether the TypeScript agent core is shared at all is unstated.
- **Instead:** Add a Phase 0 item: a small embed-interface crate, a build-dependency crate, and a link test that builds an out-of-tree cargo binary. Publish the kernels and core as one pinned package. Land the exact3 slice on interpreted TypeScript first; add leaves only if product measurements show kernel time matters.

### 4. The product showdown has no common observation point and attributes nothing

- **Issue:** The two product arms differ in UI toolkit, runtime, kernels and probably agent core at once. LLP 1226 measures frame commit in-process through the headless `vt100` backend, which the other arm does not have. Screens from two different TUIs cannot be hash-equal.
- **Why fundamental:** The headline numbers will be read as an `ibex3` result when they mostly reflect the paint stack. "p99 frame commit" names two different quantities across the arms.
- **Instead:** Have the runner own a real pty and one VT parser for both binaries. Limit cross-arm parity to patched files and the canonical transcript. Take all metrics from outside the process: time to first paint, last byte to quiescent screen, CPU time, footprint. Keep in-process `vt100` as exact3's own regression test.

### 5. S2b cannot fail for the right reason, and terminal-sink backpressure is the wrong model

- **Issue:** A 16 MiB stream is the same order as the baseline plus the retained transcript. An unbounded queue adds at most about 16 MiB and can pass LLP 1226's `<= 40 MiB` bar. In the product, a paint-throttled terminal should coalesce frames, not slow the socket; D2's projection is already a latest-value cell.
- **Why fundamental:** This is the check that justifies the `net_ops.rs` rewrite and one of LLP 1226's four properties, and neither can distinguish bounded from unbounded.
- **Instead:** Use a stream far larger than the ceiling with a discarding consumer, run two lengths, and assert the peak is flat. Keep today's unbounded channel as the mutation the check must refuse. Restate the product property as: frames coalesce, the projection is O(live tail), and retained transcript spills to the store.
