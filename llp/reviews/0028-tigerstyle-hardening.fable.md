# Panel Review — LLP 0028 Suite (Pass 1, Blind)

- **Seat:** Seat 2 (wt 2) — Fable (`claude -p --model fable --effort xhigh`)
- **Date:** 2026-12-10
- **Targets:** `llp/0028-tigerstyle-hardening.research.md`, `llp/0028.000`–`llp/0028.003`
- **Verbatim output:**

---

# LLP 0028 TigerStyle suite: panel review (one seat)

All five documents need revision. Three of the four "High ROI" rows in the parent's audit matrix rest on claims that fail against source.

Everything below comes from reading source; I built and ran nothing. The documents cite `06a87f6` as HEAD, but HEAD is `748be3f`, ten commits later. The cited line numbers match `748be3f` (`weak_cells` is at `gc.rs:602/841` in `06a87f6`, `622/884` now).

| Document | Verdict |
|---|---|
| 0028 research | REVISE |
| 0028.000 C fast-path kernel | REVISE: split it; land the constants half, defer decomposition |
| 0028.001 moving GC | REVISE |
| 0028.002 rooting and scratch | REVISE: keep §2.1, drop the Tier 1 migration |
| 0028.003 snapshots and agent | REVISE: snapshot half is sound, agent half has two false premises |

## 0028.002 — rooting (most serious)

**1. The "108 leak sites compound forever" claim does not hold on the paths the RFC names.**
- **Boundaries already truncate.** `ibex_slow_call_native`, `ibex_slow_construct` and `ibex_slow_call_builtin` each hold a `RootScope` across the whole builtin call (`slow_calls.rs:173, 250, 437`). Its `Drop` truncates the handle stack (`root.rs:359-363`), and `call_value_inner` pops unconditionally (`vm_exec.rs:120`).
- **OOM examples are terminal anyway.** `descriptor.rs:29-47`, the `array.rs` sites and the `iter_ops.rs` `ensure_*` functions return `Result<_, OutOfMemory>`. Every `alloc_gc` error path latches or poisons the heap (`gc.rs:535-589`). The latch clears only on template install (`gc_snapshot.rs:424`), and reset clears handles (`realm_template_reset.rs:550`).
- **"Rollout stopped after 6 files" is wrong.** `root_scope()` appears 273 times across 50 production files.
- **Why it matters.** The RFC rewrites about 230 `push_root` sites in nine files, four of them at 1,449–1,480 lines. A wrong migration creates a real missing-root bug where today there is a benign imbalance.
- **Instead.** Land the §2.1 balance assertion first, at the turn boundary only, exempting the two drain-phase roots (`fuel.rs:815-818`). I did not audit all 33 `extern "C"` entries in `slow.rs` (only 4 open a scope); the assertion will find any persistent leak. For inner imbalances, add `let mut scope = vm.root_scope(); let vm = scope.vm();` at the top of each function. That fixes every `?` path without touching index-based `root_at`.

**2. The "unbudgeted `Vec<Value>`" item is not fixed by migrating.** `RootScope::slice_to_vec` (`root.rs:334`) does the same unbudgeted copy and is already used at `slow_calls.rs:194, 269, 303, 410`. Fix it once there or drop the item.

## 0028.001 — GC

**1. §2.2 solves the wrong problem.**
- **The loops are already bounded.** `changed` is set only when `old_ptr` advanced (`gc.rs:710-711`). The trailing scan runs only when `scan < old_ptr` (`gc.rs:717-725`), and `old_ptr` is capped by `old_limit` (`gc.rs:457`).
- **The real defect is quadratic time.** Insert `wm.set(k[i], k[i+1])` for i descending with only `k[0]` rooted. Each pass revives one key, giving N passes over N entries inside a stop-the-world pause that fuel cannot interrupt. This is derived from the loop, not measured.
- **The proposed bound permits exactly that.** `max_passes = entries + 2` is the quadratic case. It also cannot be computed up front, because `weak_cells` grows during the loop (`gc_snapshot.rs:54`).
- **"Break safely" is not safe.** `clear_dead_weak_entries` would tombstone entries whose keys are live but not yet rewritten (`gc_snapshot.rs:24-25`), silently dropping live WeakMap entries.
- **Instead.** Drop the pass cap. Either lift the "no algorithm change" non-goal and move to a linear worklist ephemeron pass, or file the quadratic pause as its own issue.

**2. §2.1 does not deliver zero-allocation GC, and the premise is overstated.**
- **Other mid-GC allocations remain:**
  - `to_vec` plus `alloc_external` in `evacuate_cell` (`gc_snapshot.rs:152-154`)
  - `live_object_shapes.resize` (`vm_config.rs:456-457`)
  - `take(young_externals)` (`gc.rs:741`)
  - `external_free.push` (`gc.rs:752, 1065`)
- **`weak_cells` is not unbounded.** It costs 4 host bytes per live 32-byte `CollectionCell` (`cell.rs:363-371`).
- **Instead.** Scope this as an allocator-churn fix: iterate `remembered` by reference, clear it, and keep the buffer. That needs no new `Heap` fields.

**3. The post-GC graph verifier is quadratic under the plan's own test mode.** With `IBEX_GC_STRESS=1` every allocation runs `collect_minor` (`gc.rs:436, 563-569`), so a full template and old-gen walk happens per allocation. Run the full walk after major GC only.

The O(1) structural asserts are fine. They overlap `assert_heap_wf` (`aux_budget.rs:183`), which runs only under GC stress.

## 0028.003 — snapshots and agent

**1. The fuel-conservation invariant is false by design.**
- **Evidence.** `settle_fuel_reservation` explicitly handles `actual_spent > reserved` (`tools/mod.rs:339-340`), because the VM grants bounded nested overdraw (`fuel.rs:246-263`, cap 65,536 at `vm.rs:35`).
- **Why it matters.** The parent puts `TaskBudget` asserts in the always-on tier. Under `panic = "abort"` that is a guest-reachable host abort, which breaks the suite's own rule.
- **Instead.** Assert `spent <= reserved + nested_overdraw_cap`, or drop it.

**2. The mutex-poison premise is self-contradictory.** With `panic = "abort"` (`Cargo.toml:39, 47`) and no `catch_unwind` in `ibex-agent`, `ibex-vm` or `ibex-standalone`, poison is unobservable in release. In unwind builds the proposed `debug_assert!` panics exactly as `unwrap()` does. Drop `lock_unpoisoned`.

**3. No fundamental concerns with `SnapshotDecodeBudget`.** Decode runs before validation. A dead external costs 1 wire byte for one `ExternalPayload` (`snapshot_restore.rs:181-198`), and the agent accepts 128 MiB imports (`worker/mod.rs:46`). Growth is linear in input, not a compact bomb, but large enough to justify the budget.

## 0028.000 — C kernel

**1. The verification plan cannot detect a regression from the §2.3 decomposition.**
- **GC stress disables the code under test.** 68 `gc_stress` guards switch off the allocating fast paths (for example `dispatch_fast_w18.c:345, 444`), so the `IBEX_C_ASSERTS=1 IBEX_GC_STRESS=1` leg exercises them least.
- **The JS suites run a release binary.** `tests/conformance.mjs:12` uses `target/release/ibex3`, where `IBEX_ASSERT` compiles to nothing.
- **There is no fast-versus-slow differential harness.**
- **Instead.** Split the RFC. Land the constant renames, layout locks and warnings now, verified by byte-identical object files. Defer decomposition until a fast-path kill switch and a differential run exist.

**2. §2.1 uses two mechanisms where one suffices.**
- **The generated header cannot reach its users.** `dispatch_fast_inline.h` has 13 raw ID comparisons, and `ibex-aot` emits raw IDs (`emit_call.rs:314, 476`; `emit.rs:977`). The RFC's own self-containment rule bars both from including it.
- **Instead.** Use the existing `c_abi_parity.rs` pattern of hand-written macros plus `_Static_assert` (lines 82-123) for `BID_*` as well, with no `build.rs` source parser.
- **Cap constraint.** `dispatch_abi.h` is 1,416 lines and `dispatch_fast_inline.h` is 1,473, so the constants need a new header that AOT must also embed.

**3. Only one of the six cited loops is a real hazard.** Four are bounded by construction over stack-local or freshly built tables (`dispatch_fast_w18.c:462-493, 532-558`). The real one is `:380-429`: `hcap` is sized from the cage-read `clive` (`:348`), but `live_cnt` entries are inserted. A mismatch spins forever. `if (live_cnt != clive) return 0;` fixes it and can ship today.

## 0028 — research

The core conclusion is right: no blanket rewrite, skip the Verus cores, do not split the dispatch loop.

1. **Re-pin the SHA and say where the baseline was measured.** Every land-or-withdraw gate compares against it.
2. **The audit matrix inherits the errors above.** These are the "108 leaks", the "unbounded" loops, "only 6 files", and always-on `TaskBudget` asserts.
3. **No past bug is mapped to a proposed assertion.** The Pass 12–13 regression tests I sampled are stale-guard semantic bugs (instanceof cache, `Object.assign` from dict shapes, RegExp split species). None of the listed assertions would catch those. A cheap test: revert a few Pass 9–13 fixes and see which proposed instrument fires.
