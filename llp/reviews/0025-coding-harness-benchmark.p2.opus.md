# Panel Review — LLP 0025 + exact3 LLP 1226 (Pass 2, Blind)

- **Seat:** Seat 4 (wt 4) — Opus (`claude -p --model opus --effort xhigh`)
- **Date:** 2026-12-08
- **Target:** `ibex3/llp/0025-coding-harness-benchmark.rfc.md` + `exact3/llp/1226-interactive-coding-harness-tui-host.rfc.md`
- **Verbatim output:**

---

**Not READY.** I found five fundamental issues, most serious first. I checked them against the exact3 tree. I couldn't read the ibex3 checkout (permission denied), so I haven't verified anything that depends on ibex3's own code.

**1. LLP 1226 targets the wrong app: exact3 already has a dogfoodable coding harness, `apps/unbridled`.**
- It landed in HEAD (`40471bcde`) under LLP 1211, which governs `apps/unbridled/`.
- It already does most of what 1226 plans to build: live SSE streaming on worker threads (`src/openrouter.rs`), `bash` with process-group timeout and cancel, a durable session, an `ibex3` tool, inline and fullscreen modes, a headless `-p` mode, and a `vt100` test suite.
- 1226 never mentions it. Instead it upgrades `apps/harness`, a static fixture demo, into a second coding-agent terminal app in the same repo.
- Why it matters: exact3 would carry two products that compete, and 0025's `exact3-harness` arm would measure a build nobody uses daily.
- Instead: make `unbridled` the product arm by adding a `--replay-url` / `vt100` capture mode, or state outright that 1226 replaces or absorbs it. Leave `apps/harness` as a fixture.

**2. The embedded, long-lived `ibex-standalone` host breaks the conditions LLP 1211 was approved under.**
- LLP 1211's owner waiver for terminal apps has guardrail #3: "one computation door (`Calls::take_calls` → `Reply::Called`), and strictly stateless `ibex3` `RealmTemplate` (LLP 1208 D3)".
- 1211 D7 and the property `1211/native-call-door-and-stateless-ibex` forbid keeping authoritative state in a VM heap, because an out-of-memory fault or turn timeout would destroy it.
- 1226 does the opposite. It adds a second JS carrier outside `js/api`, with its own tokio reactor and fetch/spawn/fs/sqlite, and it puts the transcript and SQLite handle inside the TypeScript realm.
- Its "turn/capability tokens" would be minted by that realm. P14 says only the runner mints a capability.
- It also hits two lines in `rules/DEFERRED.md`, and records no trade or waiver for either:
  - "SQLite in an app … No app links it".
  - The Scope rule that "no second slice of a fresh substrate opens" before the first is shipped and measured on hardware. 1226 opens three new substrates at once: the standalone host, C11 leaves linked into exact3, and `node:sqlite`.
- Instead, use the design 1211 already chose:
  - Rust keeps the I/O, on worker threads behind `Calls`.
  - TypeScript holds turn logic as pure reducers on `js/ibex`, the way `apps/vim` does.
  - `.ibx.ts` kernels are pure functions.
- If a stateful TypeScript host really is the goal, that means amending 1208 D3 and 1211 with an owner waiver, not adding a Cargo feature.

**3. Neither RFC owns the interface between them.**
- 0025's Phase 0 changes the `ibex build --aot` CLI, which packages a standalone executable.
- 1226 builds with `cargo build -p harness-terminal` and compiles TypeScript and C11 leaves in `build.rs`. That needs two things no Phase 0 item provides:
  - `ibex-standalone` as a library that can run its event loop on a non-main thread and wake a foreign host loop.
  - `ibex-aot` / C11 leaf generation as a build dependency, which also requires a C compiler in exact3's build.
- exact3 pins only `ibex-bc/compile/heap/seam/value/vm`. Nothing in exact3 references `.ibx.ts`, `ibex-aot` or `ibex-standalone`, and tokio and hyper are not in `Cargo.lock`.
- The shared "kernel sources and SHA-256 vectors" live in ibex3's `bench/` directory. Bench files are not a crate, so exact3 has no way to consume them.
- Instead: pin down that interface first (W3), in whichever repo owns it, or drop the embedding and use issue 2's design.

**4. The product comparison has no parity check and doesn't isolate the ibex3 question.**
- `exact3-harness` and `bun-ink-harness` differ at once in renderer, HTTP stack, SQLite and JS runtime.
- No logical-screen SHA can match across two different renderers, so nothing proves both binaries did the same work.
- That breaks the fairness contract in 0025 §2, which is that RFC's core claim.
- It also brings back a full JS terminal UI (Ink) in ibex3's bench, which Pass 1 and LLP 0019.001 had removed, and it ties ibex3's scorecard to an exact3 binary.
- Instead: base the ibex3-vs-Bun claim only on the five headless arms, which do have parity checks. If a product comparison is kept, record it as descriptive only, checked by transcript and patched-file hashes. Otherwise drop it.

**5. The primary DX ratchet rewards a looser verifier.**
- "% verified clean without edits" over a frozen set of broken or near-miss drafts goes up whenever the verifier accepts more, including drafts that are actually wrong.
- The corpus is 20–30 drafts from the same three kernels the team is tuning diagnostics against, so it will be overfit.
- Instead: label each draft with ground truth (should accept / should reject, with the reason), and score accept precision and recall, not just acceptance. Keep a held-out split that the diagnostics work never sees, and add fresh drafts at each milestone.
