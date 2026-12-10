# Panel Review — LLP 0028 Suite (Pass 1, Blind)

- **Seat:** Seat 3 (wt 3) — Astra (`codex exec -s read-only -m gpt-6-astra -c model_reasoning_effort="max"`)
- **Date:** 2026-12-10
- **Targets:** `llp/0028-tigerstyle-hardening.research.md`, `llp/0028.000`–`llp/0028.003`
- **Verbatim output:**

---

**REVISE the suite.** I read all five drafts and the three constraint documents. I checked source at `06a87f6`; the checkout is now `748be3f`. Links below use current line numbers, and the cited behavior exists at both commits. This was a read-only source review; I did not rerun tests or proofs.

| Document | Verdict | Fundamental concerns |
|---|---|---|
| 0028 — research | **REVISE** | Incorporate findings below, particularly the overstated rooting audit |
| 0028.000 — C kernel | **REVISE** | Finding 4 |
| 0028.001 — moving GC | **REVISE** | Finding 2 |
| 0028.002 — rooting and scratch | **REVISE** | Finding 5; re-scope the migration |
| 0028.003 — snapshots and agent | **REVISE** | Findings 1 and 3 |

1. **The proposed fuel invariant would abort valid executions.**  
   [0028.003:58](/Users/ccheever/projects/ibex3/llp/0028.003-tigerstyle-snapshots-and-agent-state-machine.rfc.md:58) requires `actual_spent + refund == reserved_fuel`. But [fuel.rs:221](/Users/ccheever/projects/ibex3/crates/ibex-vm/src/fuel.rs:221) deliberately permits bounded nested overdraw, increasing spending beyond the original grant. [TaskBudget::settle_fuel_reservation:327](/Users/ccheever/projects/ibex3/crates/ibex-agent/src/tools/mod.rs:327) explicitly handles this by charging `actual_spent - reserved` when spending exceeds the reservation. This is an existing execution contract, not accounting drift. With [release `panic = "abort"`](/Users/ccheever/projects/ibex3/Cargo.toml:39), the proposed always-on assertion turns legitimate budget handling into host termination.

   **Instead:** assert the two existing settlement cases: refund unused reservation, or debit excess spending. Include bounded overdraw and additional fuel grants in any conservation equation.

2. **The ephemeron cutoff cannot “break safely” into successful GC completion.**  
   [0028.001:49](/Users/ccheever/projects/ibex3/llp/0028.001-tigerstyle-moving-gc.rfc.md:49) proposes a fixed entry-count bound followed by a release-mode break. However, the fixpoint’s Cheney scan discovers additional weak collections during iteration ([gc.rs:985](/Users/ccheever/projects/ibex3/crates/ibex-heap/src/gc.rs:985)); counting initially discovered entries therefore does not establish the proposed bound. More fundamentally, the following phase treats unforwarded keys as dead ([gc.rs:1002](/Users/ccheever/projects/ibex3/crates/ibex-heap/src/gc.rs:1002)). Leaving before convergence can discard reachable entries and proceed with incomplete evacuation.

   **Instead:** derive a conservative bound from kernel-owned heap capacity and a justified monotone progress measure. Exhausting that bound must take an explicit failed-collection path that preserves source storage and poisons the VM, consistent with [existing major-GC failure handling](/Users/ccheever/projects/ibex3/crates/ibex-heap/src/gc.rs:1015). It must never mean successful collection.

3. **Section-count charging does not establish the promised snapshot memory bound.**  
   [0028.003:37–39](/Users/ccheever/projects/ibex3/llp/0028.003-tigerstyle-snapshots-and-agent-state-machine.rfc.md:37) budgets fixed per-entry costs at section headers. Actual decoding also allocates variable-size string contents in [Reader::str](/Users/ccheever/projects/ibex3/crates/ibex-vm/src/snapshot.rs:211), external payload copies in [snapshot_restore.rs:183](/Users/ccheever/projects/ibex3/crates/ibex-vm/src/snapshot_restore.rs:183), and region-sized validation indexes in [SnapshotCells::new](/Users/ccheever/projects/ibex3/crates/ibex-vm/src/snapshot_validate.rs:28). Those allocations are not bounded by charging the listed table counts. The validator is also invoked before the fresh VM’s geometry check ([snapshot_restore.rs:372](/Users/ccheever/projects/ibex3/crates/ibex-vm/src/snapshot_restore.rs:372)).

   **Instead:** carry one budget through decoding **and validation**, charging variable payload lengths and allocation capacities before reservation. Validate region sizes against the requested configuration before constructing validation indexes. Use fallible reservations. Header-count checks remain useful, but cannot carry the advertised containment claim alone.

4. **C probe exhaustion uses the wrong failure contract.**  
   [0028.000:76](/Users/ccheever/projects/ibex3/llp/0028.000-tigerstyle-c-fastpath-kernel.rfc.md:76) calls `return 0` “fail closed.” In this interface, zero means ordinary fast-path miss: [dispatch.c:1406–1415](/Users/ccheever/projects/ibex3/crates/ibex-vm/src/dispatch.c:1406) proceeds into the Rust implementation. Moreover, the growth helper has already changed collection storage and nursery allocation before reaching the probes being bounded ([dispatch_fast_w18.c:389](/Users/ccheever/projects/ibex3/crates/ibex-vm/src/dispatch_fast_w18.c:389)). The Rust rebuild path itself retains an unbounded probe loop ([collection_hash.rs:500](/Users/ccheever/projects/ibex3/crates/ibex-vm/src/collection_hash.rs:500)). Thus this design neither establishes operation-level termination under the stated corruption model nor provides a safe ordinary fallback after partial mutation.

   **Instead:** distinguish miss, success, and invalid-state failure, and propagate invalid state to a VM error. Keep fallback exits before mutation, or construct replacement state privately and commit only after validation.

5. **The “108 confirmed leaks” do not justify the prescribed 24-file migration.**  
   [0028.002:20–25](/Users/ccheever/projects/ibex3/llp/0028.002-tigerstyle-vm-rooting-and-scratch.rfc.md:20) treats lexical `push_root`/`?` ordering as confirmed persistent leakage. Several explicit examples contradict that interpretation: `materialize_desc_obj` captures errors inside a closure, then pops before propagating them ([descriptor.rs:473](/Users/ccheever/projects/ibex3/crates/ibex-vm/src/descriptor.rs:473), cleanup at 515–517); `builtin_define_property` cleans up a throwing `parse_descriptor` through `inspect_err` ([descriptor.rs:554](/Users/ccheever/projects/ibex3/crates/ibex-vm/src/descriptor.rs:554)); and native-call boundaries already have an enclosing [RootScope](/Users/ccheever/projects/ibex3/crates/ibex-vm/src/slow_calls.rs:173). These examples do not support the claimed forever-growing root stack across caught guest exceptions.

   **Instead:** distinguish local cleanup gaps from roots retained beyond their enclosing operation. Establish those lifetimes with call-path analysis and boundary regression tests, then migrate the demonstrated problems. Retain the concrete scratch-budget work; replace the “108 confirmed” completion criterion and mandatory whole-file migrations with evidence-backed scope.
