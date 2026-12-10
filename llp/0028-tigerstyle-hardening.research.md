# LLP 0028: Selective TigerStyle Hardening of `ibex3`

**Type:** Research
**Status:** Implemented (2026-12-10; revised through two blind 5-seat / 4-family panel passes by Neon, Fable, Astra, Opus, and Grok; all 4 sub-RFCs implemented, blind code-reviewed by Neon + Astra, benchmarked A/B against `748be3f`, and verified green)
**Systems:** VM, Heap, Snapshot, Agent
**Author:** Charlie Cheever
**Implementer:** Antigravity / Charlie Cheever
**Date:** 2026-12-10
**Revised:** 2026-12-10 (Pass 2 final lockstep amendments: reconciled `0028.001` post-major EPT/remembered/integrity-poisoning semantics; fixed `0028.002` `enter_closure_inner` balance [no drain-root exemption], OOM/poisoned-heap guard condition, sparse-Array 32 GiB `Vec::with_capacity` fix in `collections_builtins.rs:78` + `fuel.rs:{488,516,536}`, and the 4 remaining `extern "C"` slow paths; fixed `0028.003` to drop the heap-multiple input cap [valid snapshots embed uncharged `.ibc` modules], share `Heap::compute_layout` for pre-validation geometry + 8-byte alignment checks, cap quadratic `accessor_slots` in `validate_shape_table`, move `assert_heap_wf()` after `sync_state_from_heap()`, and slim the agent half to targeted `WireArtifactTable` + `TaskBudget` unit tests & invariants.)
**Related:** LLP 0000, LLP 0001, LLP 0005.001, LLP 0005.002, LLP 0014.003, LLP 0015, LLP 0015.001, LLP 0017.000, LLP 0026.001

---

## 1. Summary & Question

This research LLP evaluates a concrete engineering question on `HEAD` (`748be3f`, post-Pass 13 hardening and PR #8 binary-size optimizations):

> *"Would any part of `ibex3` benefit from being rewritten TigerStyle — and where would TigerStyle be counterproductive or violate `ibex3`'s hard latency/size/proof budgets?"*

**TigerStyle** (TigerBeetle's systems-engineering discipline: Safety > Performance > Developer Experience) emphasizes paired compile-time and runtime invariants, explicit resource/loop bounds, zero mid-critical-section allocator churn, strict compiler warnings, and making illegal states fail fast or unrepresentable.

### Core Conclusion (5/5 Unanimous Across 4 Families)

A blanket rewrite (or porting core crates to Zig) would be a mistake: `ibex3` **already** has formal machine-checked proofs covering its five core security modules (Verus 285 obligations, Lean 4 42 theorems, Z3 5+8 checks, CBMC 11 harnesses — see [TCB.md](../TCB.md)), a bounded mmap VA cage, deterministic fuel, `IBEX_GC_STRESS=1`, 9 libFuzzer+ASan targets, and `ibex-verify` host-schedule DST.

Two passes of blind 5-seat panel review (`llp/reviews/0028-tigerstyle-hardening{,.p2}.{neon,fable,astra,opus,grok}.md`) stripped out every naive syntax-counting false positive and converged on **four surgical, zero-hot-path-cost hardening tracks** targeting verified, concrete failure modes on `HEAD` (`748be3f`):

1. **C fast-path ABI layout locks, warnings, and real `T1b` loop fix (`0028.000` — 5/5 READY):** Across 15 C files (`15,577` LOC), `ibex_heap::*Cell` field offsets (`~563+` raw `memcpy(..., p + N, ...)`) and `BuiltinId` constants (`324` raw `bid == NNNu` checks) have **zero** compile-time offset locks between Rust and C; there are zero kernel-cursor `IBEX_ASSERT`s; C warnings omit `-Wshadow`/`-Wimplicit-fallthrough`/`-Wundef`/`-Wstrict-prototypes`; and `dispatch_fast_w18.c:380-429` has a **real `T1b` infinite-loop bug** (`hcap` sized from cage-read `clive` while inserting `live_cnt` entries — spinning forever if `live_cnt != clive`) paired with an unbounded Rust probe in `collection_hash.rs:500`.
2. **Moving GC structural invariants, integrity-failure isolation & post-major verifier (`0028.001`):** `crates/ibex-heap/src/{gc.rs, gc_snapshot.rs, gc_telemetry.rs}` (`1,966` LOC, `114` `unsafe` blocks) lacks O(1) entry/exit structural invariant assertions, lacks a debug/stress post-major full-heap pointer/EPT/`external_bytes` verifier, treats corrupt forwarding headers via host-aborting `panic!` (`gc.rs:675,933,939`, `gc_snapshot.rs:99`), and lacks explicit collector-integrity-failure poisoning distinct from recoverable OOM.
3. **Boundary root-stack balance guards & real guest-sized `Vec` DoS/T2 fixes (`0028.002`):** 29 of 33 `slow.rs` FFI entries, 4 `extern "C"` slow paths bypassing `vm_from_state`, and `fuel.rs:519-520` (popping *before* `dispatch_native`) lack root-balance assertions/truncation; and **`collections_builtins.rs:78`** runs `Vec::with_capacity(len)` on sparse arrays (`length` up to $2^{32}-1$, triggering a ~32 GiB allocation from a few bytes of JS!), alongside unbudgeted `Vec` copies in `collections_builtins.rs:{64,93,103,126,177}`, `RootScope::slice_to_vec`, `vm_exec.rs:53`, and `fuel.rs:{488,516,536}`.
4. **Pre-validation `IBS0` geometry/alignment/amplification bounds & narrow agent checks (`0028.003`):** `snapshot_restore.rs` runs `validate_snapshot_image` (including `SnapshotCells::new` and potentially quadratic per-shape `accessor_slots` in `validate_shape_table`) **before** checking target `Heap` geometry (`snapshot_restore.rs:398`) or 8-byte alignment (`gc_snapshot.rs:365` host-aborts on unaligned lengths!), and `SnapshotCells` exposes a panicking `Index<&u32>` (`snapshot_validate.rs:86`). In `ibex-agent`, `WireArtifactTable` and `TaskBudget::settle_fuel_reservation` get clean invariant checks & unit tests.

---

## 2. Adapting TigerStyle to `ibex3`'s Hard Constraints

1. **Performance-safe assertion tiers (preserving `<= 1.0× Hermes` in `rules/RULES.md`):**
   - **Cold / boundary assertions (always-on in release):** O(1) GC structural invariants at GC entry/exit, snapshot serialize-side invariants, and `WireArtifactTable` O(1) invariants. Cost: nanoseconds per GC/snapshot/turn.
   - **Hot / O(heap) assertions (debug / `IBEX_C_ASSERTS=1` / `IBEX_GC_STRESS=1` / `__CPROVER__` only):** `IBEX_ASSERT` in C on kernel-owned cursors (`vm`, `cage`, `nursery_ptr` — **never** on guest-corruptible cage fields under `T1b`), RAII `SlowEntryGuard` root-balance checks across C→Rust slow paths + `dispatch_native` (when heap is not poisoned/OOM-latched), and post-major-only full heap graph verification.
2. **Never crash the host on untrusted guest input (`T1b` / `panic = "abort"`):**
   - `Cargo.toml:39,47` sets `panic = "abort"` in release. Any condition triggerable by untrusted JS, `.ibc`, `.ibs`, corrupted in-cage bytes, or NDJSON wire frames MUST fail closed with `Err(...)` / `DISPATCH_OOM` / `DISPATCH_VERIFY_ERR` — **never** `assert!` or `.unwrap()`.

---

## 3. Final Approved Portfolio (Post-Pass 2 Panel)

| Sub-RFC | Panel Verdict (Pass 2) | Final Scope |
|---|---|---|
| **[0028.000](./0028.000-tigerstyle-c-fastpath-kernel.rfc.md)** | **5/5 READY** | Self-contained `dispatch_cell_layout.h` (embedded by `ibex-aot`, keeping `dispatch_abi.h`/`dispatch_fast_inline.h` under 1,500L) locked via `offset_of!` + `_Static_assert` in `c_abi_parity.rs`; `__CPROVER__`-wired kernel-only `IBEX_ASSERT`; stricter C warnings; fix `clive != live_cnt` in `dispatch_fast_w18.c:368` & `collection_hash.rs:500`. |
| **[0028.001](./0028.001-tigerstyle-moving-gc.rfc.md)** | **3/5 READY + 2 precision fixes folded** | O(1) `assert_structural_invariants()` at GC entry/exit; generation-honest post-major full heap/EPT/`external_bytes` verifier (handling `FLAG_HOST_ARENA`, all 3 `ArrayBuffer` EPT kinds, and `FLAG_EXTERNAL`) + post-minor `[scan_start, old_ptr)` check; distinct `integrity_err` terminal poisoning on impossible ephemeron non-progress or corrupt forwarding headers; `young_externals` buffer reuse (`remembered` kept consistent with existing `remembered_overflow` test). |
| **[0028.002](./0028.002-tigerstyle-vm-rooting-and-scratch.rfc.md)** | **2/5 READY + 3 precision fixes folded** | RAII `SlowEntryGuard` on `vm_from_state` + routing remaining 4 `extern "C"` slow paths (`modules_rt.rs:1143`, `aot_rt.rs:403,424,438`) + `dispatch_native`/`call_value_inner`/`enter_closure_inner` root-balance guards (exact balance on `Ok`/`Err` when `!heap.is_poisoned()`; `fuel.rs:519` pop moved after `dispatch_native`); fix **sparse-Array 32 GiB `Vec::with_capacity` DoS** in `collections_builtins.rs:78` + budget `collect_iterable_with_method` (`64,78,93,103,126,177`), `RootScope::try_slice_to_scratch`, `vm_exec.rs:53`, `fuel.rs:{488,516,536}`; fix confirmed inner leaks in `descriptor.rs`/`array.rs`. |
| **[0028.003](./0028.003-tigerstyle-snapshots-and-agent-state-machine.rfc.md)** | **Pass 2 precision fixes folded** | Share pure `Heap::compute_layout(max_heap_bytes)` to enforce region geometry AND 8-byte alignment (`Err(VmError::Verify)` replacing `gc_snapshot.rs:365` host-abort `assert!`) **before** `validate_snapshot_image`; remove panicking `SnapshotCells` `Index`; add fallible `SnapshotCells::try_new` + cap total `accessor_slots` in `validate_shape_table` against quadratic amplification + per-section `count * min_wire <= remaining` checks (no bogus heap-multiple input cap so large embedded `.ibc` bundles still restore!); paired serialize asserts in `save_snapshot_with_prelude_caps` + `assert_heap_wf()` *after* `sync_state_from_heap()` (`snapshot_restore.rs:478`); `WireArtifactTable::assert_invariants` + `TaskBudget` two-branch settlement tests. |
| **Skip list** | **5/5 Unanimous** | 5 Verus cores, `ibex_dispatch_enter` loop, `ibex-compile`/`ibex-aot`/`ibex-ts`, leaf crates, Zig rewrites, 6th blocking check. |

---

## 4. Measured Baseline (`darwin/arm64`, `HEAD` `748be3f`, Release Build)

Captured cleanly on `748be3f` (`target/release/ibex3` built on `2026-12-10` directly from `748be3f` before any edits):

- **Binary size (`target/release/ibex3`):** `2,754,160 B` (`2.63 MiB`)
- **Reference suite (`bench/run.mjs --engines ibex3 --samples 5`):**
  - Cold boot: `boot-empty` `7.12 ms`, `boot-512str` `3.79 ms`, `boot-1400str` `4.12 ms`
  - Execution: `j1-1shape` `0.90 ms`, `j1-2shape` `0.94 ms`, `j1-4shape` `0.92 ms`, `j3-json-1m` `1.23 ms`, `j4-schema` `2.83 ms`, `j5-gen` `0.43 ms`, `j6-marked` `0.14 ms`, `j7-u8-16m` `72.37 ms`
  - Microkernels: `m-loop` `4.58 ms`, `m-call0` `4.01 ms`, `m-call1` `4.94 ms`, `m-call3` `6.27 ms`, `m-call-method` `4.95 ms`, `m-alloc-obj0` `5.32 ms`, `m-alloc-obj4` `9.33 ms`, `m-alloc-arr4` `9.35 ms`, `m-alloc-closure` `8.54 ms`, `m-alloc-concat` `12.82 ms`
- **Real-world apps (`bench/real-apps.mjs`, 10/10 pass):** `react-tsx-native` `9.0 ms`, `react-dom-ssr` `26.0 ms`, `edge-api-hono` `5.0 ms`, `graphql-engine` `31.0 ms`, `search-etl-minisearch` `50.0 ms`, `prettier-format-js` `83.0 ms`, `async-sse-pipeline` `8.0 ms`, `protocols-msgpack-xml-csv` `40.0 ms`, `spatial-delaunay-rbush` `34.0 ms`
- **GC pauses (`bench/gc-pause-bench.mjs`):** `1 MiB` minor avg `96 µs` / major `1,440 µs`; `4 MiB` minor `400 µs` / major `3,653 µs`; `16 MiB` minor `713 µs` / major `8,830 µs`; `64 MiB` minor `947 µs` / major `31,255 µs`
- **IBS0 snapshots (`bench/snapshot-bench.mjs`, 11 samples):** `boot-empty` `0.21 ms` snap boot, `boot-512str` `0.25 ms`, `boot-1400str` `0.32 ms`, `boot-heavy-init` `1.42 ms`

---

## 5. Repo-Budget & Acceptance Bar

- **Zero new blocking checks** (`rules/RULES.md:12` — stays at 5: `build`, `test`, `lint`, `caps`, `ref-check`).
- **Zero new third-party dependencies**; every non-generated source file stays `<= 1,500` lines (`caps.mjs`).
- **Working-set budget (`llp/current/`):** **11 of 15**.
- **Land-or-withdraw gate:** Each sub-RFC (`0028.000`–`0028.003`) is measured against the `748be3f` baseline above. Any sub-RFC that regresses reference/real-app execution speed beyond noise (>3% geomean or >5% on any benchmark), regresses GC pause or snapshot restore latency, breaks CBMC (`11/11`), `c_abi_parity`, `IBEX_GC_STRESS=1`, `tests/conformance.mjs`, `tests/test262-core.mjs`, or `tests/real-libs.mjs`, or materially bloats `target/release/ibex3` is **revised or withdrawn** before landing.

---

## 6. Measured Post-Implementation Receipts (`darwin/arm64`, Paired A/B vs `748be3f`)

All four sub-RFCs (`0028.000`–`0028.003`) passed their empirical land-or-withdraw gate:

- **Reference suite (`bench/run.mjs`, 7 samples paired A/B):** Exec+Micro geomean **`1.0031×`** vs `748be3f` (within noise; zero regression); 7 of 8 compiled C dispatch `.o` files are byte-identical in size (`dispatch_fast_w18.o` `+44 B` for the `live_cnt != clive` guard).
- **GC pauses (`bench/gc-pause-bench.mjs`, paired A/B):** Monomorphized `scan_cell_pointers_with` **improved major GC pauses by 23–38% across every heap size** (`1 MiB` `1,903 -> 1,171 µs`, `4 MiB` `3,163 -> 2,434 µs`, `16 MiB` `9,027 -> 6,985 µs`, `64 MiB` `33,623 -> 23,579 µs`) and beat baseline on minor GC (`64 MiB` `942 -> 905 µs`; 20× 400k promotion micro `85,504 -> 83,509 µs`).
- **Real-world apps (`bench/real-apps.mjs`, 5 samples paired A/B):** **10/10 pass**, matching or beating baseline (`prettier-format-js` `92 -> 85 ms`, `graphql-engine` `33 -> 32 ms`, `search-etl-minisearch` `51 -> 50 ms`).
- **IBS0 launch snapshots (`bench/snapshot-bench.mjs`, 11 samples paired A/B):** Identical restore boot latency (`0.23 / 0.27 / 0.34 / 1.57 ms`) and RSS.
- **Verification & blind code review:** `cargo test -p ibex-heap -p ibex-vm -p ibex-agent -p ibex-aot --no-fail-fast` 100% green; `IBEX_GC_STRESS=1` `gc_stress_regressions` + `snapshot_regression` green; debug-binary `conformance.mjs` `73/73`, `test262-core.mjs` `107/107`, `real-libs.mjs` `5/5` green with `IBEX_DEBUG_ASSERTS=1` + `SlowEntryGuard` active; `./scripts/verify-cbmc.sh` `11/11` green; `c_abi_parity` `2/2` (locking all 86 cell layout macros + 149 `BID_*` constants); `lean_differential` `4/4`; `cargo clippy --workspace --all-targets -- -D warnings`, `node scripts/caps.mjs`, `./ref-check`, and `node scripts/issue.mjs check` all green; blind dual-family diff review (`Astra` + `Neon`) findings all addressed and re-verified.
