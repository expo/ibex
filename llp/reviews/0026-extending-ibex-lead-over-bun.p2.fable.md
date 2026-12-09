# Panel Review — LLP 0026 Suite (Pass 2, Blind)

- **Seat:** Seat 2 (wt 2) — Fable (`claude -p --model fable --effort high --permission-mode plan`)
- **Date:** 2026-12-09
- **Targets:** `llp/0026-extending-ibex-lead-over-bun.research.md`, `llp/0026.000`–`llp/0026.003`
- **Verbatim output:**

---

**Pass 2 result: four documents are READY; 0026.001 needs one more revision for two small but load-bearing fixes in §2.3.**

I used file reads only (no shell, no edits), so a few symbols could not be located by search; they are listed at the end.

| # | Document | Verdict |
|---|---|---|
| 1 | `0026` research (parent) | **READY** |
| 2 | `0026.000` selective AOT / auto-select | **READY** |
| 3 | `0026.001` streaming pull / external-GC floor / nursery + malloc reclamation | **REVISE** |
| 4 | `0026.002` Tier-1 prover idioms / `--fix-contracts` | **READY** |
| 5 | `0026.003` leaf cache / double-emit dedup / parallel build | **READY** |

## Blocking issues — 0026.001 only

**B1 (soundness): §2.3.1 nursery `advise_dontneed` can discard live old-gen pages.**
- The RFC specifies `cage.advise_dontneed(self.nursery_start as usize, nursery_hwm as usize)` with `nursery_hwm` defined as the "highest offset touched".
- `Cage::advise_dontneed(start_off, len)` takes a length (`crates/ibex-heap/src/cage.rs:139-142`), and the existing sibling call passes `prev_old_ptr - from_start` (`crates/ibex-heap/src/gc.rs:1042-1043`).
- `nursery_ptr` is an absolute cage offset (`gc.rs:137`, `gc.rs:719-720`, `gc.rs:1036-1037`), so the natural `hwm = max(hwm, old_nursery_ptr)` makes the call cover `[nursery_start, nursery_start + hwm)`.
- With a full nursery that reaches 64 KiB (`TEMPLATE_END`, `gc.rs:26`) past `nursery_end`, which is `old_a_start` (`gc.rs:127`). The `page_end <= self.len` guard does not catch it.
- Whenever to-space is semi-space A, the first 64 KiB of live old-gen data is dropped (`MADV_FREE_REUSABLE` / `MADV_DONTNEED`).
- **Fix:** define `nursery_hwm` as an absolute offset and pass `(nursery_hwm - nursery_start)` as the length, clamped to `nursery_end - nursery_start`. Add a test that major-GCs with to-space in A after a full nursery and verifies the heap.

**B2 (codebase mismatch): §2.3.2 idle-GC trigger is specified against APIs and semantics that don't exist.** The S4 criterion (≤ 8.0 MiB/tab) and criterion 3(b) both depend on it.
- **Missing fields:** `vm.heap_stats()` exists (`crates/ibex-vm/src/vm.rs:1245`), but `HeapStats` has only GC pause counters and histograms (`crates/ibex-heap/src/gc_telemetry.rs:103-114`). There is no `total_alloc_bytes`, `nursery_used`, or `external_bytes`, and `Heap::external_bytes` is `pub(crate)` (`gc.rs:69`). The RFC must name the new accessor or field it adds. A minor GC resets `nursery_ptr`, so `nursery_used` alone is not a monotonic "allocated since last major" signal.
- **Wrong idle signal:** `wait_next() == None` does not mean "fully idle with zero timers". It returns `None` every 50 ms when no timer exists and also on every timer-deadline expiry (`crates/ibex-standalone/src/host/event_loop.rs:328-343`). `progressed` in `run_until_idle` reflects only queued `HostEvent`s, not fired timers (`crates/ibex-standalone/src/host/mod.rs:108-116`). As written, a `setInterval` workload never clears `idle_since` and gets a major GC plus malloc purge while active. **Fix:** also clear `idle_since` when `pop_due_timers()` is non-empty.
- **Refusal path:** `vm.collect_major()` returns `Err` when `is_module_paused_or_active()` or the turn is not idle (`vm.rs:1283-1288`). The RFC must say the idle hook ignores that error rather than propagating it with `?`.
- **Unconfirmed, must check before accepting:** the bench entry runs entirely under top-level `await` (`bench/coding-harness/entry-ibex.ts:9`). If a TLA-suspended module counts as "module paused", the idle GC never fires in S4 and neither does the nursery advise. I could not locate the definition of `is_module_paused_or_active` to confirm either way.

## READY documents

- **0026 (parent):** READY. Baseline figures spot-checked against `bench/coding-harness/history/2026-12-09-179a7af.json`; the code citations in Findings A–E that I resolved are accurate.
- **0026.000:** READY. Every cited defect is real at the cited lines (`ibex-aot/src/lib.rs:134-158`, `select.rs:180,257,306-313,321-378,856`, `select_measure.rs:205-234`, `helpers.rs:80-171`, `emit_seam.rs:540-567`). All changes only move functions from AOT to the interpreter, so there is no soundness exposure.
- **0026.002:** READY. The four prover rules are sound as specified, and the citations match (`verify_t1_eval.rs:943-966,1017-1051,1146-1213`, `verify_summary.rs:816-848`). `I53Bin` is exact-or-trap on `i32` (`ibex-ts/src/ir.rs:695-698`), so reclassifying the original `03`/`08` drafts as must-reject is correct.
- **0026.003:** READY. `link_module_path` and `check_and_certify_linked` exist (`ibex-ts/src/lib.rs:155,209`). The Tier A key covers the verifier binary plus linked input, and the C double-emit is real (`native_resolver.rs:193` vs `:204`).

## Not blocking (fix in passing)

- **0026.001 §2.2:** the snapshot-restore formula reads `self.external_bytes` one line before it is assigned (`gc_snapshot.rs:388-389`); use the `ext_bytes` argument.
- **0026.003 §2.1.1:** `module_content_hash_v2` returns `u64`, not `String` (`emit_rs.rs:38-43`). Only the C emit is a true duplicate: the hash uses `emit_js(esm_exports: true)` (`emit_rs.rs:52-59`) while the wrapper uses `esm_exports: false` (`emit_seam.rs:540-547`), so "JS emitted once" cannot keep the same hash.
- **0026.003 §2.2:**
  - The field is `linked.combined`, not `combined_bytes`.
  - Length-prefix the variable-width key fields.
  - On Linux, default to `$HOME/.cache` when `$XDG_CACHE_HOME` is unset, or the cache is off on most machines.
  - Commit to keying on host CPU for `--target-cpu native` instead of leaving the "or".
- **0026.000 §2.1.2:** `__ibxImpl` / `__ibxFns` / `__ibxNs` / `__IBX_DECLINE` are module-scope `const` locals in the emitted JS (`emit_seam.rs:553-575`) and may not appear as string atoms. Anchoring on the `"__ibx_leaf$<stem>"` literal plus `NewClosure` descendants is the safer rule; the criterion-1 unit test will catch a miss either way.
- **0026.002 §2.3:** `apply_assign` is a free function with no fact store (`verify_t1_eval.rs:900-901,935-937`), so "`self.facts`" means a signature change across its recursive call sites.

## Not verified

- `scope.rs:247-272` (cited in 0026.000): file not located.
- The JS-side pull size behind the "16 KiB per read" claim: only the Rust default was seen (`fetch_bridge.rs:329`, `net_ops.rs:95`).
- The names `LinFactStore` and `sim_step_stmts` (cited in 0026.002): not located.
