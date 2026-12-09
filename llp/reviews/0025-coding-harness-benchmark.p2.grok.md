# Panel Review — LLP 0025 + exact3 LLP 1226 (Pass 2, Blind)

- **Seat:** Seat 5 (wt 5) — Grok (`grok -p -m grok-4.7 --effort xhigh`)
- **Date:** 2026-12-08
- **Target:** `ibex3/llp/0025-coding-harness-benchmark.rfc.md` + `exact3/llp/1226-interactive-coding-harness-tui-host.rfc.md`
- **Verbatim output:**

---

I'll review both RFCs against the governing LLPs and the code they depend on, and report only load-bearing problems.The leaves-only arm cannot be built as specified, and the interactive host cannot meet the streaming and launch bars on the terminal that exists today. Those two breaks come first. The two RFCs also measure different agent programs.

**1. `--aot-text-budget-kb 0` does not build "C11 leaves + interpreted JS".**

`ibex-leaves` is defined as `ibex build --aot --aot-text-budget-kb 0`, and the RFC treats that as flag forwarding onto the existing selective-AOT packer. That pipeline does not work that way.

- `ibex build --aot` always emits the whole module. `build_aot_cli_binary` sets `compile_mask: None` and never reads a budget (`crates/ibex-standalone/src/bin/ibex_support/helpers.rs`).
- Native `.ibx.ts` leaves are linked only on that same whole-program path (`IbxLinkMode::AotSeam` is tied to `opts.aot` in `ibex.rs`). The non-AOT stub lowers leaves to JS.
- The packer that does understand `--aot-text-budget-kb` fail-closes when zero compiled functions still exceed the cap (`ibex-aot/src/select.rs`, the "minimal AOT object" error). LLP 0024 already measured about 22 KiB of helper `.text` before the first function, so a 0 KiB budget is rejected. A successful small budget still links `libibex_standalone_aot_rt.a`.

So `ibex-leaves` minus `ibex-interp` is not the marginal cost of the three leaves, and `ibex-hybrid-128` minus `ibex-leaves` is not the marginal cost of 128 KiB of JS AOT. The five-arm table, which is the point of LLP 0025, does not isolate what it claims.

Ship a real link mode: interpreter stub plus SEAM leaves, no `build_aot_cli_binary`. Run `--aot-select` / `--aot-text-budget-kb 128` only as a masked AOT build that shares that leaf linkage. Compare those two binaries.

**2. LLP 1226's product cannot hit its own streaming and cold-start bars on `exact-terminal`, and it restates LLP 0019.001 without the mechanisms that RFC already found necessary.**

LLP 0019.001 (Active) is the embed design: long-lived TypeScript realm, Contract owns transient UI, `install_cli_host_embedded`, async ticketed calls, single-flight invalidation, viewport-bounded projections, `IBEXBIN1` stub. The ibex3 half of that API exists. The exact3 half does not: there is no `tui-stub`, `CallHandler::call` is synchronous, and the poll loop waits only on stdin.

`host/terminal/src/term/unix.rs` clamps that wait to 8–250 ms. Nothing else wakes the UI. `HostEvent::Wake` is handled as a no-op, and there is no inbound host-call event. A projection that changes on the worker thread is invisible until the next poll timeout, so a 4 ms p99 from token to painted frame is not available on this host. D4's "frame commit" needs an explicit wake fd (the one 0019.001 §3.2 specifies) before that number means anything.

CoreEngine also cancels the previous ticket when the same resource is asked again (`engine/core-data/src/lib.rs`, "the first request is released and cancelled by the second"). S2a is 50,000 SSE events. Per-batch `deliver` on that door drops in-flight reads. 0019.001 §3.3's single-flight `Clean` / `InFlight` / `InFlightDirty` coalescing is what prevents that. 1226 does not specify it.

D4's cold-start bar has the same problem. LLP 0019's published `marked` CLI cold start is already 22.5 ms spawn-to-exit for the JS stub alone. S1 adds terminal boot, a loopback SSE turn, a `read` tool, paint, and exit, and asks for a median of 25 ms. The runtime being embedded already spends the budget.

Build the harness as an app on the 0019.001 stub (`exact-tui-stub-net` plus the sqlite profile): land the wake fd, async `Call` delivery, and single-flight invalidate before any agent loop. Set the S1 and size bars from a measured stub-plus-sqlite binary, using the size-optimized stub profile rather than a fresh `cargo build --release -p harness-terminal` number.

**3. The seam does not have one program under test.**

LLP 0025's headless driver (turn loop, patch apply, permissions, SQLite, tools) lives in `ibex3/bench/coding-harness`. LLP 1226 reimplements that same orchestration in `apps/harness` TypeScript. The product arm `bun-ink-harness` is a third loop under `bench/coding-harness/bun-tui/`. Shared SHA-256 parity covers only `sse_frame`, `myers_diff`, and `fuzzy_rank`.

exact3 does not link `ibex3/bench`, and ibex3 does not link exact3, so nothing keeps those loops the same. Headless S1–S4 will not predict the dogfood binary, and `exact3-harness` versus `bun-ink-harness` mixes presenter, host I/O, kernel dialect, and agent logic.

Keep one TypeScript agent as the program under test. Headless arms compile it onto `io-ibex` and `io-bun` with the paired kernels. Interactive arms host that same `.ibc` in the terminal stub and under Ink. The product delta is then presentation and host I/O.
