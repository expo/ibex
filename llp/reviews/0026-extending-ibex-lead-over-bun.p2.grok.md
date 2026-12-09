# Panel Review — LLP 0026 Suite (Pass 2, Blind)

- **Seat:** Seat 5 (wt 5) — Grok (`grok -m grok-4.7 --effort high -p`)
- **Date:** 2026-12-09
- **Targets:** `llp/0026-extending-ibex-lead-over-bun.research.md`, `llp/0026.000`–`llp/0026.003`
- **Verbatim output:**

---

I'll review the five revised LLP 0026 documents against the codebase and report only remaining soundness, security, or mismatch blockers.The revised texts are in. Next I’ll check the cited line numbers and the load-bearing mechanisms against the current source.| Document | Verdict |
|---|---|
| `llp/0026-extending-ibex-lead-over-bun.research.md` | **READY** |
| `llp/0026.000-selective-aot-leaf-and-cost-aware-auto-select.rfc.md` | **READY** |
| `llp/0026.001-adaptive-external-gc-and-lazy-standalone-shims.rfc.md` | **REVISE** |
| `llp/0026.002-ibx-ts-tier1-prover-idioms-and-autofix-dx.rfc.md` | **READY** |
| `llp/0026.003-incremental-ibx-leaf-object-cache.rfc.md` | **READY** |

## `0026.001` — blocking

1. **Nursery `advise_dontneed` call corrupts live old-gen.** `Cage::advise_dontneed` takes `(start_off, len)` (`crates/ibex-heap/src/cage.rs:139`). The from-space call passes a length: `advise_dontneed(from_start, prev_old_ptr - from_start)` (`crates/ibex-heap/src/gc.rs:1042-1043`). §2.3.1 instead specifies `advise_dontneed(nursery_start, nursery_hwm)` and describes the existing call as `advise_dontneed(from_start, prev_old_ptr)`. `nursery_hwm` is defined as the highest nursery offset, the same absolute cage offset as `nursery_ptr` / `old_nursery_ptr`. `TEMPLATE_END` is `64 KiB` (`crates/ibex-heap/src/gc.rs:26`), so a full 4 MiB nursery high-water mark passed as `len` madvises `64 KiB` past `nursery_end` into the live old generation. On Apple that is `MADV_FREE_REUSABLE` (`cage.rs:144`), inside `page_end <= cage.len`, so those pages can be discarded. Pass the byte length `nursery_hwm - nursery_start` (same shape as the from-space call). `poison_range(start, end)` at `gc.rs:1040` is the `(start, end)` API; `advise_dontneed` is not.

2. **Idle-GC trigger does not match `Vm::heap_stats` or the dirty-nursery state.** §2.3.2 keys the once-only idle GC off `vm.heap_stats().total_alloc_bytes`, `nursery_used`, and `external_bytes`. `HeapStats` is only minor/major pause counters (`crates/ibex-heap/src/gc_telemetry.rs:103-114`); `Vm::heap_stats` returns that struct (`crates/ibex-vm/src/vm.rs:1245-1246`). There is no `total_alloc_bytes`. `nursery_used` exists only as a local in `charged_bytes` (`gc.rs:328`) and is `0` after minor GC resets `nursery_ptr` (`gc.rs:719-720`) — the S4 case where the 4 MiB nursery stays dirty in `phys_footprint`. The specified predicate never sees that state, so the idle major GC that is supposed to advise those pages does not run.

3. **Snapshot floor formula reads the pre-restore counter.** §2.2 site 3 prescribes `self.external_bytes.saturating_mul(2).max(MIN_EXTERNAL_GC_BYTES).min(max_heap/2)` at `gc_snapshot.rs:388`. That line is `(max_heap_bytes / 2).min(4 MiB)`, and `self.external_bytes = ext_bytes` happens on the next line (`gc_snapshot.rs:388-389`). A literal edit uses the stale counter (0 on a fresh heap) and installs a `512 KiB` threshold under a restored multi-MiB external set. Use the `ext_bytes` parameter, after it is the heap's live external total.
