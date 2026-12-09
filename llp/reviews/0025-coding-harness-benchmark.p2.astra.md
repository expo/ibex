# Panel Review — LLP 0025 + exact3 LLP 1226 (Pass 2, Blind)

- **Seat:** Seat 3 (wt 3) — Astra (`codex exec -s read-only -m gpt-6-astra -c model_reasoning_effort="max"`)
- **Date:** 2026-12-08
- **Target:** `ibex3/llp/0025-coding-harness-benchmark.rfc.md` + `exact3/llp/1226-interactive-coding-harness-tui-host.rfc.md`
- **Verbatim output:**

---

1. **LLP 1226 conflicts with binding dependency decisions.** Exact’s [DEFERRED.md](/Users/ccheever/projects/exact3/rules/DEFERRED.md:55) excludes SQLite from apps, and Ibex’s [NOT-DOING.md](/Users/ccheever/projects/ibex3/rules/NOT-DOING.md:38) explicitly defers Exact integration of native C11 leaves until post-Beta reopening. These affect the product’s persistence and kernel architecture; the terminal-host waiver does not establish these additional exceptions. **Instead:** explicitly reopen those decisions, or keep SQLite/native leaves in the headless benchmark while the Exact product uses its own store and emitted-JS kernels. Compare canonical logical transcripts across persistence implementations.

2. **The embedded host does not currently satisfy the promised session ownership.** The existing standalone runtime has process-wide network-worker and cancellation state in [net_ops.rs](/Users/ccheever/projects/ibex3/crates/ibex-standalone/src/host/net_ops.rs:98), plus thread-local event loops, configuration, file handles and SQLite connections. Host installation resets those tables. Moving execution onto a worker does not turn this into session-owned state. This makes Phase 0 materially larger than flag forwarding and streaming repairs, and ten separate processes cannot validate the claimed isolation. **Instead:** make a session-owned embedded-host API an upstream prerequisite, with explicit teardown, and verify two concurrent sessions plus destruction/recreation while I/O remains outstanding.

3. **The headline fleet metric does not measure the physical-memory quantity claimed.** macOS `phys_footprint` accounts primarily for charged dirty memory, including compressed/swapped allocations; clean executable pages are not counted once as the RFC asserts. Linux PSS measures proportional resident memory. The [installed Apple manual](/usr/share/man/man1/footprint.1:283) distinguishes these explicitly. This matters when comparing native executable text against JIT and heap allocations: the score can favor different architectures because of accounting semantics. **Instead:** report OS-specific memory-pressure metrics separately, and use a distinct deduplicated resident-working-set measurement for the “shared executable pages counted once” claim. Measure one and ten instances to distinguish fixed shared cost from additional-session cost.
