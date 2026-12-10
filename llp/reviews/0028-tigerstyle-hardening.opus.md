# Panel Review — LLP 0028 Suite (Pass 1, Blind)

- **Seat:** Seat 4 (wt 4) — Opus (`claude -p --model opus --effort xhigh`)
- **Date:** 2026-12-10
- **Targets:** `llp/0028-tigerstyle-hardening.research.md`, `llp/0028.000`–`llp/0028.003`
- **Verbatim output:**

---

I verified against actual HEAD, which is **`748be3f`**, not `06a87f6`. `06a87f6` is an ancestor, and the core crates have changed by about 2.4k lines since (`ibex-heap/src/lib.rs` +165, `gc.rs` +89, `dispatch_fast_w16.c` +196, plus PR #8's binary-size work). Most line citations still match; a few have drifted (the `build.rs:87-94` warning flags are now at `:130-133`).

## Verdicts

| Doc | Verdict |
|---|---|
| 0028 research | **REVISE**: the core premise doesn't hold on HEAD |
| 0028.000 C kernel | **REVISE**: keep §2.1 and §2.4, cut §2.3.5, narrow §2.2 |
| 0028.001 GC | **REVISE**: §2.2 would add a use-after-free; this is the most serious issue in the suite |
| 0028.002 rooting | **DROP as written**: its main premise is false |
| 0028.003 snapshot/agent | **REVISE**: one proposed invariant is false; the agent half is mostly moot |

---

## 0028 (research): REVISE

**1. The core conclusion doesn't survive a check against the code.** In each sub-RFC, the headline hazard is already handled by something on HEAD. Details are in the sections below:
- the "unbounded" loops already terminate;
- the root "leaks" are reclaimed at call boundaries;
- mutex poisoning can't happen under `panic = "abort"`;
- snapshot decoding is already linear in input size and capped at the import gate.

The audit counted syntax (asserts, `unwrap`s, `push_root`s, line counts) rather than failures someone can actually reach. **Instead:** require each problem statement to name a reachable failure (this input leads to this bad outcome). Collapse the suite to the parts that survive:
- C layout lock: `OFF_*` constants plus `_Static_assert`, `BID_*` generation, stricter warnings.
- A few debug-only checks: a sampled post-GC graph verifier, a root-balance check at builtin boundaries, a snapshot size precondition, and a debug bijection check on `WireArtifactTable`.

**2. The land-or-withdraw baseline (§4) was measured on `06a87f6`.** Re-measure on HEAD before any A/B comparison, especially binary size, since PR #8 landed after it.

## 0028.000 (C fast-path kernel): REVISE

**1. The loop-bounding rationale (§1.4 and §2.3.5) is false.**
- The cited probes run over tables the same function has just built:
  - `dispatch_fast_w18.c:421-429`, `:548-559` and `:714-723` probe freshly filled nursery tables sized to a load factor below 3/4 (`:382`, `:532`, `:693`).
  - `:493` and `:650` probe a 128-slot table on the C stack holding at most 64 entries (`:468-470`).
- Execution is single-threaded, so an in-cage attacker can't change these tables mid-loop.
- The growth loops are already capped: `clive >= 255u` bails at `:350`, `elen > 510u` at `:355`, `hcap > 512u` at `:383`, and `alen > 64u` at `:462`.
- The probes that matter for the in-cage attacker model, over *existing* tables, are already bounded with `for (_p < hcap)` at `dispatch_coll.c:59,124,224,352`.
- **Instead:** drop §2.3.5, or turn it into a debug-only check.

**2. `IBEX_ASSERT` has little it can legitimately assert in a try-then-fall-back layer.** Almost every check reads guest-controlled cage data, so it must `return 0`, not assert.
- §2.2's own alignment example, `((uint32_t)v & 7u) == 0u` on a cage-derived value, breaks its own rule. It would also fail the CBMC harnesses, which treat cage contents as symbolic.
- Nursery bounds are already checked at every C→Rust transition by `assert_heap_wf` (`aux_budget.rs:183-209`).
- Verification step 4.3 runs these asserts under `IBEX_GC_STRESS=1`. That setting disables the allocating fast paths: about 68 `gc_stress` gates, e.g. `dispatch_fast_w18.c:345,444` and `dispatch_native.c:433,556,630,641`. So the nursery-bump asserts would never run there.
- **Instead:** limit `IBEX_ASSERT` to invariants on `VmState`, and get coverage from plain debug `cargo test` plus fuzzing.

**3. The mega-function split is a readability refactor presented as safety work, and its constraints conflict.**
- The files are already at 1,416–1,473 lines:

| File | Lines |
|---|---|
| `dispatch_abi.h` | 1,416 |
| `dispatch_fast_extra.c` | 1,425 |
| `dispatch_native.c` | 1,428 |
| `dispatch_coll.c` | 1,428 |
| `dispatch.c` | 1,438 |
| `dispatch_fast_inline.h` | 1,473 |

- `build.rs:84-91` compiles each `.c` file as its own unit with no C link-time optimization. So "split across files" and the §3 requirement of `static inline` can't both hold, unless the helpers use the single-unit `.inc.c` pattern the repo already uses.
- `BuiltinId` values are explicit and already fixed by the `.ibc` format (the verifier's allowlist is checked exhaustively in `llp0015_hardening.rs`). So "an enum edit silently corrupts memory" is a low risk.
- The real drift hazard is the roughly 1,155 raw `memcpy(.., p + N, ..)` field reads with no offset lock. §2.1 fixes that and should be the centre of this RFC.

## 0028.001 (moving GC): REVISE

**1. §2.2's "break safely" would add a use-after-free, and the bound it adds is unnecessary.**
- Leaving the ephemeron fixpoint early leaves entries whose keys became live in the last pass. `clear_dead_weak_entries` (`gc.rs:728`) keeps them, but their values still point into the nursery, which is then reset and poisoned (`gc.rs:761-766`). Those values are left dangling.
- The loop already terminates on its own. `changed` is set only when `old_ptr` advances (`gc.rs:710-712`), or when a newly evacuated cell is scanned (`:721-722`), which also requires `old_ptr` to have advanced. So the iteration count is bounded by the size of the old generation.
- A `max_passes` computed up front is also wrong, because `weak_cells` grows during the loop (`:785`).
- **Instead:** don't add the bound; at most add a `debug_assert!` that each pass makes progress. If a bound is ever wanted, hitting it must call `poison()` and return `Err`, never `break`.

**2. §2.1's premise is overstated, and the fix as written undoes the memory accounting.**
- `weak_cells` holds one `u32` per live WeakMap/WeakSet cell. Each cell is a `CollectionCell` that is already charged to the heap, so the vector is bounded at about 1/8 of `max_heap_bytes`, not unbounded.
- The GC also allocates elsewhere (`gc.rs:741`, `:752`, `:1065`), so three scratch buffers don't make GC allocation-free.
- `remembered_charged_bytes` is released after every minor GC (`:767-770`). Keeping the remembered set's capacity without keeping its charge would hold memory that isn't accounted for, the opposite of the goal.
- **Instead:** keep the remembered set's capacity *and* its charge; drop the weak-scratch machinery.

**3. Running the full-heap verifier on every GC under stress makes stress runs quadratic.** Under `IBEX_GC_STRESS`, every allocation forces a `collect_minor` (`gc.rs:436`, `:563-567`), so each allocation would cost O(heap). The verifier also runs in every debug `cargo test`, which counts against the 60-second blocking `test` budget. **Instead:** run it on major GCs, on every Nth minor GC, or at turn boundaries.

## 0028.002 (rooting): DROP as written

**1. The "leaks" are reclaimed at call boundaries.**
- `pop_roots` truncates the root stack to a saved depth (`vm.rs:731-733`), and `RootScope`'s `Drop` truncates to its mark (`root.rs:358-363`).
- Every path from the interpreter into a builtin is wrapped by one of these:
  - `ibex_slow_call_native` (`slow_calls.rs:173`)
  - `ibex_slow_call_builtin` (`slow_calls.rs:437`)
  - `call_value_inner`, which pops unconditionally (`vm_exec.rs:120`)
  - `ibex_slow_get_by_id` (`slow.rs:547/560`)
- So a guest loop that catches repeated `TypeError`s can't build up entries. The "leaks forever, then exhausts aux memory" claim in §1.3 doesn't hold.
- The out-of-memory cases don't matter either: OOM latches the heap for the rest of the turn (`gc.rs:220-225`).
- "Rollout stopped after 6 files" is also wrong: 51 production files already use `root_scope()`. Six is the number with no manual rooting left at all.

**2. It targets the wrong bug class.** With a moving GC, the memory-safety hazard is a raw `Value`/`HeapPtr32` held across an allocation, which becomes stale after evacuation. That is the Phase 2 work in TCB.md §3 and §4.5. The §4.1 metric ("0 `?`-after-`push_root` sites") measures the harmless over-retention case, and the audit script it re-runs isn't in `scripts/`. **Instead:**
- Make `dispatch_native`/`call_builtin` truncate the root stack to its entry depth. That covers the remaining host-entry gap: `fuel.rs:519-520` pops *before* calling `dispatch_native`.
- Keep a debug root-balance assert at those boundaries.
- Put the migration effort into the Phase 2 `Local<'a>` work, guided by actual `IBEX_GC_STRESS` failures in `ptr_to_raw` (`gc.rs:293-319`).

## 0028.003 (snapshots and agent): REVISE

**1. The fuel-conservation assertion is false by design.**
- `settle_fuel_reservation` (`ibex-agent/src/tools/mod.rs:327-342`) explicitly handles `actual_spent > reserved`, and the VM grants bounded nested overdraw (`ibex-vm/src/fuel.rs:141-146`).
- So `actual_spent + refund == reserved_fuel` fails whenever guest code triggers that overdraw, which it can. That breaks the RFC's own rule against asserting conditions the guest controls.
- **Instead:** assert `spent <= reserved + nested_overdraw_cap`, or drop the assertion.

**2. The mutex-poisoning concern can't occur in release.**
- Both release profiles use `panic = "abort"` (`Cargo.toml:39,47`), and `ibex-agent` has no `catch_unwind`. The first panic kills the process, so no thread ever sees a poisoned lock.
- `lock_unpoisoned` would only change test builds, where it would hide the original panic and carry on with possibly half-updated state. That is the opposite of TigerStyle.
- The three `Option::unwrap()` sites are already guarded: early returns at `worker/dispatch.rs:551-583`, and the `is_some()` guard at `:816`.
- **Instead:** drop §2.2.2.

**3. `SnapshotDecodeBudget` is heavier than it needs to be.**
- Every section loop consumes at least one input byte per entry and fails at end of input, so memory use is already linear in input length.
- The only untrusted entry point already caps the snapshot at 128 MiB (`session/checkpoint.rs:15,337`). The actual gap is that this cap doesn't depend on `max_heap_bytes`.
- **Instead:** add one O(1) check at restore entry (`bytes.len() <= k·max_heap_bytes + C`) plus `count <= remaining / min_wire_bytes` per section. That gives the same guarantee without per-entry size estimates across 17 sections that would drift as struct layouts change.
- Keep the serialize-side asserts and the removal of the panicking `SnapshotCells` `Index` impl; both are cheap.

I couldn't check the claim that audit passes 1–13 "repeatedly caught bugs" in these four areas: the `git log` queries needed approval, so I skipped them. Everything above comes from reading the code on HEAD.
