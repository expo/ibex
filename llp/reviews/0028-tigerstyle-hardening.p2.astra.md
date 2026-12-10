# Panel Review — LLP 0028 Suite (Pass 2, Blind)

- **Seat:** Seat 3 (wt 3) — Astra (`codex exec -s read-only -m gpt-6-astra -c model_reasoning_effort="max"`)
- **Date:** 2026-12-10
- **Targets:** Revised `llp/0028-tigerstyle-hardening.research.md`, `llp/0028.000`–`llp/0028.003`
- **Verbatim output:**

---

| Document | Verdict |
|---|---|
| 0028 — Research | **REVISE** — end-to-end containment claims need the corrections below |
| 0028.000 — C fast-path kernel | **READY** |
| 0028.001 — Moving GC | **REVISE** |
| 0028.002 — Rooting and scratch | **READY** |
| 0028.003 — Snapshots and agent state | **REVISE** |

1. **0028.001: Integrity failure still enters a recoverable OOM path.** [§2.2](/Users/ccheever/projects/ibex3/llp/0028.001-tigerstyle-moving-gc.rfc.md:51) prescribes setting `oom` when the convergence invariant fails. At HEAD, minor GC then performs weak-entry cleanup and attempts major GC, which can return success; it does not guarantee poisoning. Major failure also does not roll back. This contradicts the required terminal failure on an invalid collector state. Separate integrity failure from ordinary allocation exhaustion, preserving recovery only for the latter. Evidence: [gc.rs](/Users/ccheever/projects/ibex3/crates/ibex-heap/src/gc.rs:727).

2. **0028.003: The specified charging coverage does not establish an end-to-end validation bound.** Beyond decoded tables and `SnapshotCells`, HEAD constructs derived validation state. In particular, [per-shape accessor summaries](/Users/ccheever/projects/ibex3/crates/ibex-vm/src/snapshot_restore.rs:678) can consume quadratic memory relative to the serialized shape table, before `SnapshotCells` is constructed. Wire-count checks and the listed payload/index charges cannot bound that amplification. The design must explicitly include derived validator allocations and their growth in the same budget; otherwise its central containment claim remains unsupported.

3. **0028.003: Snapshot size is not bounded by a small multiple of the configured heap at HEAD.** The [proposed input ceiling](/Users/ccheever/projects/ibex3/llp/0028.003-tigerstyle-snapshots-and-agent-state-machine.rfc.md:37) assumes otherwise. HEAD retains loaded bytecode outside `Heap` accounting and [embeds those modules in snapshots](/Users/ccheever/projects/ibex3/crates/ibex-vm/src/snapshot.rs:622). Consequently, valid existing snapshots can exceed that ceiling despite a small live heap. This conflicts with the stated compatibility requirement. Input/module limits need an explicit admission policy rather than being inferred from heap geometry.
