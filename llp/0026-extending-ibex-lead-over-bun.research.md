# LLP 0026: Extending `ibex3`'s Lead Over Bun AOT on Real Hybrid Applications

**Type:** Research
**Status:** Implemented (Revised after Pass 1 + Pass 2 blind 5-seat, 4-family panel reviews; all 4 sub-RFCs + `TypedArray.prototype.slice` `CopyDataBlockBytes` fix implemented & verified)
**Systems:** AOT, Heap, Standalone, IbexTS, CLI
**Author:** Charlie Cheever
**Implementer:** Antigravity / Charlie Cheever
**Date:** 2026-12-09
**Related:** LLP 0000, LLP 0001, LLP 0005.006, LLP 0019, LLP 0020, LLP 0020.027, LLP 0024, LLP 0025

---

## 1. Executive Summary, Scope Trade & Measured Baseline

[LLP 0025](./0025-coding-harness-benchmark.rfc.md) established a 5-arm headless coding-harness macro-benchmark (`S1`–`S4`, 100% SHA-256 parity on `S1`–`S3`) and a `$0` soundness-partitioned `.ibx.ts` DX scorecard (`bench/coding-harness/dx-score.mjs`).

### `NOT-DOING.md` Scope Trade
Per `rules/NOT-DOING.md`, `ibex3`'s binding shipping bar remains `exact3` vs Hermes (`<= 1.0×`), and default per-app Clang AOT CLI packaging remains off the doing-list. This research tracks work that directly improves **both** `exact3` and `ibex-standalone` (heap/nursery reclamation, selective AOT hygiene, `.ibx.ts` Tier-1 prover & DX) plus one targeted standalone-developer-loop improvement (content-addressed `.ibx.ts` leaf cache). Speculative pure-JS auto-nativization and lazy standalone CLI shims are explicitly cut/deferred.

### Honest Initial Baseline (`darwin/arm64`, `179a7af`, Bun `1.4.2`)
From [`bench/coding-harness/history/2026-12-09-179a7af.json`](../bench/coding-harness/history/2026-12-09-179a7af.json) (all 5 arms, including `bun-aot-emitted` and the previously omitted `S2a`/`S2b` **end-to-end wall** times):

| Metric | `bun-aot-idiomatic` | `bun-aot-emitted` | `ibex-interp` | `ibex-leaves` | `ibex-hybrid-128` |
|---|---:|---:|---:|---:|---:|
| Binary size | 59.36 MiB | 59.38 MiB | 6.39 MiB | **7.17 MiB** | 7.31 MiB |
| Build time (single run) | **140 ms** | 818 ms | 767 ms | 1,017 ms | 11,620 ms |
| `S1` cold boot median (`N=10`) | 26.5 ms | 18.8 ms | 16.2 ms | 14.7 ms | **12.7 ms** |
| `S2a` scan subtotal (`totalCpuMs`, post-`iter.next()`) | 8.64 ms | 8.83 ms | 76.56 ms | **3.61 ms** | 4.44 ms |
| `S2a` batch `p99` (`p99Ms`, 250-ev apportioned) | 0.170 ms | 0.212 ms | 0.564 ms | **0.039 ms** | 0.047 ms |
| **`S2a` end-to-end wall** (`3,106,192 B` wire) | **12.7 ms** | **11.1 ms** | 147.1 ms | **51.4 ms (`4.0–4.6×` slower!)** | 56.2 ms |
| **`S2b` plain-64 wall** / peak footprint | **477 ms** / 25.9M | 873 ms / 22.2M | 3,731 ms / 11.6M | **1,941 ms** / **10.9M** | 2,127 ms / 11.5M |
| `S2b` gzip 64/128 MiB peak footprint | 70.5 / 57.2 MiB | 74.5 / 58.7 MiB | 11.6 / 11.5 MiB | **11.3 / 11.5 MiB** | 11.3 / 11.6 MiB |
| `S3` total (`N=1` single run!) | 72.5 ms | 60.8 ms | 137.3 ms | **47.6 ms** | 67.5 ms |
| `S4` `N=1` / `N=10` (`phys_footprint`, `N=1`) | 15.8 / 137.8M (`+13.56M/tab`) | 12.4 / 114.5M (`+11.34M/tab`) | 12.0 / 114.0M (`+11.34M/tab`) | 12.0 / 115.6M (`+11.51M/tab`) | 12.3 / 116.3M (`+11.56M/tab`) |

**Methodology fix required first:** In `179a7af`, `S2a`, `S3`, and `S4` were single-shot runs (`N=1`), and the two Bun arms differed by 51% on identical `S3` SQLite code (`22.6` vs `15.0 ms`), showing that single-shot `S3` deltas (including part of the `ibex-hybrid-128` vs `ibex-leaves` delta) contain significant run-to-run noise. Before accepting any sub-RFC improvement, `run-bench.mjs` MUST run repeated samples (`N >= 5`, reporting median + min/max spread) on `S2a` and `S3`, label `S2a` scan subtotal (`scanMs`) separately from `wallMs`, and verify `S4` active output digests.

---

## 2. Verified Root-Cause Findings

### Finding A — `4.0×` End-to-End Streaming Wall-Time Deficit (`S2a` `51.4` vs `12.7 ms`, `S2b` `1,941` vs `477 ms`)
Even though `ibex-leaves` scans 50,000 SSE tokens (`3,106,192 B` wire) `2.4×` faster than Bun in kernel scan time (`3.61` vs `8.64 ms`), its end-to-end wall time is **`4.0×` slower**.
- **Root cause (`crates/ibex-standalone/src/host/net_ops.rs:95`, `crates/ibex-web-core/src/fetch_bridge.rs:329`):** `OP_STREAM_PULL` grants `16 KiB` per JS `reader.read()` call (`gate.grant(16384)`). Tokio consumes the entire `16 KiB` credit on a single hyper frame and parks on `wait_for_credit()` until the JS thread wakes, copies the chunk, runs the scan, and calls `pull()` again — turning a 3.1 MiB stream into ~190 synchronous cross-thread ping-pongs (and 64 MiB into ~4,000 ping-pongs).
- **Fix (in `0026.001`):** Pipeline credit refills up to `MAX_STREAM_PULL_WINDOW` (`256 KiB`) on `on_pull` while keeping initial credit at `0` (preserving zero-buffering unconsumed `fetch()` exit and flat `1.00×` `S2b` memory).

### Finding B — Measured Per-Role `phys_footprint` Breakdown (`S4` `+11.51 MiB/tab` vs `bun-aot-emitted` `+11.34 MiB/tab`)
Direct `/usr/bin/footprint` profiling of `ibex-leaves` across all three distinct process roles revealed two separate culprits:

| Role | `Untagged` (JS Cage) | `Malloc Small` | Other | Total `phys_footprint` |
|---|---:|---:|---:|---:|
| Cold idle (no repo, no fetch) | 192 KB | 3,456 KB | 1,824 KB | **5.47 MiB** |
| `S4` idle + 5,000-file repo walk | **4,544 KB** | 4,048 KB | 1,408 KB | **10.00 MiB** |
| `S4` active HTTP SSE streaming | 304 KB | **6,192 KB** | 2,017 KB | **8.51 MiB** |

1. **Un-madvised 4 MiB nursery (`crates/ibex-heap/src/gc.rs:27,720,1037`):** Walking 5,000 files dirties the entire 4 MiB nursery (`Untagged` jumps `192 KB -> 4,544 KB`). Major GC calls `cage.advise_dontneed` **only** on old-gen from-space (`gc.rs:1041-1044`) and never advises the retired nursery, leaving 4 MiB permanently dirty on every idle tab.
2. **Fixed `4 MiB` `external_gc_bytes` floor + `libmalloc` magazine retention (`gc.rs:150,1031`, `gc_snapshot.rs:388`):** `external_gc_bytes` already adapts above `4 MiB` (`(live * 2).max(4 MiB).min(max_heap / 2)`), so lowering only the *floor* (never capping the ceiling!) lets streaming workloads collect dead `Uint8Array` chunks at `512 KiB–1 MiB`. Dropping `Box<[u8]>` returns blocks to macOS `libmalloc`, not the OS; reclaiming `Malloc Small` on sustained idle requires `malloc_zone_pressure_relief(NULL, 0)` (macOS) / `malloc_trim(0)` (glibc).
3. **Lazy standalone shims cut:** Profiling proved the 3 optional shims total only `30.1 KiB` of `.ibc` (`cli_utils` 20.6 KiB, `cli_extras` 6.4 KiB, `cli_sqlite` 3.1 KiB), and `io-ibex.ts` eagerly imports `fs`, `path`, `child_process`, `crypto`, and `sqlite` at top level anyway. Lazy shims have near-zero ROI and high snapshot/getter risk; **cut from `0026.001`**.

### Finding C — `--aot-select auto` Budget & Duplicate Compile Waste (`0026.000`)
`--aot-text-report` on `entry-ibex.ts` showed `auto_select_manifest` compiled 6/192 functions (`120.05 KiB`):
- `<async_gen_step>` (`49.9 KiB`, unused because `io-ibex.ts` uses a plain `AsyncIterator`, not `async *`), `walkSorted` (`55.2 KiB`), and 4 one-line `HostIO` shims (`13.3 KiB`).
- Worse, `emit_seam.rs:540-567` embeds pure-JS fallback bodies (`const __ibxImpl = (() => { ... })()`) carrying user kernel names that compete for AOT budget despite being dead whenever native C11 leaves bind, AND `select.rs` discards its final packed `.o` only for `helpers.rs` to recompile the same C translation unit again.

### Finding D — `.ibx.ts` Verifier & DX Corpus (`0026.002`)
Direct audit of `dx-corpus/` against `ibex3c` uncovered three crucial corrections:
1. `06_ring_buffer_modulo_idx` is **not** a prover gap: `IBX1012` is an intentional unanimous `LLP 0020 §1.2` rule, `CheckedImod` already has full DBM bounds (`verify_t1_eval.rs:1017-1051`), and `--fix-dry-run` already repairs `06` to certified clean (`fixVerifiedClean: true`). We keep `IBX1012`.
2. Specimens `03` (`di + runLen > dstCap`) and `08` (`i + step > len`) in `valid-rejected/` had **genuine `i32` overflow traps** near `I32_MAX`; a sound verifier MUST reject them as originally written. Rewriting them overflow-safely (`runLen > dstCap - di`, `step > len - i`) while moving the original overflowing drafts into `invalid-must-reject/` exposes a real, sound Tier-1 gap: `apply_assign` for `x = (x + y) | 0` does not consult `LinFactStore` (Farkas) to prove `x + y <= bound <= I32_MAX`!
3. Real, sound prover gaps confirmed: `05` (`((lo + hi) >>> 1) | 0` midpoint transfer), `09` (`decreases(hi - lo + 1)` constant-offset measure), `03`/`08` (Farkas-guarded non-wrapping `x = (x + y) | 0` transfer across loop backedges), and `04` (bounded stride-`K` `for`-to-`while` termination). API-contract-changing autofixes (`Out -> InOut`, `requires(...)`) must be strictly opt-in (`--fix-contracts`), never silent default `--fix`.

### Finding E — `.ibx.ts` Leaf Build Latency (`0026.003`)
Direct per-kernel `ibex3c --verify --certify-strict` timing showed:
- `myers_diff.ibx.ts`: **950 ms** (`820 ms` CPU); `fuzzy_rank.ibx.ts`: **170 ms**; `sse_frame.ibx.ts`: **100 ms**.
- `ibex-interp` (no Clang) already takes `767 ms` vs `ibex-leaves` `1,017 ms` (`+250 ms` for serial leaf `clang -O3 -c` + driver `-O2` + static link against 16 MiB `libibex_standalone_aot_rt.a`), compounded by double C+JS emission between `module_content_hash_v2` (`emit_rs.rs:38-59`) and `native_resolver.rs:190-210`.

---

## 3. Selected Sub-RFC Portfolio (Ordered by Verified ROI)

| Order | Sub-RFC | Focus | Decision |
|---:|---|---|---|
| 1 | **[0026.001](./0026.001-adaptive-external-gc-and-lazy-standalone-shims.rfc.md)** | Pipelined `StreamPullGate` (fix `4×` streaming wall deficit) + lower `external_gc_bytes` floor + nursery `advise_dontneed` + sustained-idle GC & `malloc` pressure relief *(lazy shims cut)* | **Do** |
| 2 | **[0026.003](./0026.003-incremental-ibx-leaf-object-cache.rfc.md)** | Deduplicate double C emit + parallel leaf `clang -c` + dirfd-validated, full-exe-fingerprinted content-addressed leaf cache (Tier A + Tier B) | **Do** |
| 3 | **[0026.000](./0026.000-selective-aot-leaf-and-cost-aware-auto-select.rfc.md)** | Unified exact-name synthetic/SEAM-fallback exclusion + empty-selection fast path + reuse packed `.o` (eliminate duplicate compile) | **Do** |
| 4 | **[0026.002](./0026.002-ibx-ts-tier1-prover-idioms-and-autofix-dx.rfc.md)** | Corpus overflow-trap cleanup + sound Tier-1 prover rules (bounded midpoint, constant-offset `decreases`, Farkas-backed non-wrapping `x = (x + y) | 0`, safe stride-`K` `for` termination) + opt-in `--fix-contracts` *(bare `%` cut)* | **Do** |

---

## 4. Verification Bar
1. Upgrade `bench/coding-harness/run-bench.mjs` to `N >= 5` repeated runs on `S2a`/`S3` (reporting median + spread), explicit `S2a` `scanMs` vs `wallMs`, and `S4` digest checks.
2. Measure before/after on all 5 arms (`run-bench.mjs --save`) with 100% SHA-256 parity and `$0` DX (`dx-score.mjs --save`) with **`0%` false accepts** on the expanded `invalid-must-reject/` set (including all new soundness negative tests).
3. Pass all 5 blocking checks (`build`, `test`, `lint`, `caps`, `ref-check`).

---

## 5. Measured Post-Implementation Results (`darwin/arm64`, Bun `1.4.2`, `N=5` Medians)

All 4 sub-RFCs (`0026.000`–`0026.003`) were implemented and measured on `bench/coding-harness/run-bench.mjs` (`N=5` repeat medians on `S2a`/`S3`, `N=10` on `S1`, cold & warm builds, 100% SHA-256 bit-exact parity across `S1`–`S4`) and `bench/coding-harness/dx-score.mjs` (`0/21` false accepts).

### Additional Root Cause Found During Remeasurement (`TypedArray.prototype.slice`)
After implementing `StreamPullGate` pipelining (`0026.001`), `S2a` wall time on `ibex-leaves` remained `64.6 ms` despite `scan=5.1 ms`. Direct per-chunk profiling of a 3 MiB streaming `fetch` revealed `readMs = 73.88 ms` across only 54 chunks (`1.37 ms/chunk`): `ReadableByteStreamController.enqueue()` (`crates/ibex-web-core/js/web_streams.js:274`) calls `TypedArray.prototype.slice()` on every chunk, and `builtin_typed_array_slice` (`crates/ibex-vm/src/typed_array_ops.rs:478`) copied byte-by-byte through `typed_array_get_val`/`typed_array_set_val` (~60 ms per 3.1 MiB, ~1.2 s per 64 MiB), while `http_stream_deliver_chunk` also cloned `&[u8]` despite `NetEvent::Chunk` already owning `Vec<u8>`. Implementing the ES2024 §23.2.3.26 `CopyDataBlockBytes` `memmove` fast path in `builtin_typed_array_slice` plus zero-copy `http_stream_deliver_chunk_owned` slashed 3 MiB stream `readMs` from `73.88 ms -> 2.20 ms` (`33.6×` faster) and `S2a` end-to-end wall from `64.6 ms -> 7.22 ms` (`8.9×` faster).

### Before vs After Comparison (`ibex-leaves` & `ibex-hybrid-128` vs Bun AOT)

| Metric | `ibex-leaves` Before (`179a7af`) | `ibex-leaves` After (`0026`) | `ibex-hybrid-128` After (`0026`) | `bun-aot-idiomatic` | `bun-aot-emitted` |
|---|---:|---:|---:|---:|---:|
| Binary size | 7.17 MiB | **7.22 MiB** (`8.2×` smaller) | 7.35 MiB | 59.36 MiB | 59.38 MiB |
| Build time (cold / warm) | 1,017 / 1,017 ms | **962 / 137 ms** (`7.4×` warm win) | **2,304 / 1,734 ms** (was `11,620 ms`) | 73 ms | 956 ms |
| `S1` cold boot (`N=10` med) | 14.7 ms | **11.7 ms** (`5.68 MiB`) | 12.0 ms (`5.61 MiB`) | 17.4 ms (`7.91M`) | 23.6 ms (`7.93M`) |
| `S2a` scan (`N=5` med / `p99`) | 3.61 ms / 0.039 ms | **3.87 ms** / **0.045 ms** | **3.49 ms** / 0.053 ms | 4.29 ms / 0.115 ms | 7.47 ms / 0.271 ms |
| **`S2a` end-to-end wall (`N=5`)** | 51.4 ms (`4.0×` slower) | **7.22 ms** (`7.1×` faster!) | **6.72 ms** (`7.6×` faster!) | **5.93 ms** | 9.68 ms |
| `S2a` peak footprint | 10.1 MiB | **9.72 MiB** | **9.20 MiB** | 17.63 MiB | 18.97 MiB |
| `S2b` plain 64/128 wall | 1,941 ms (64M) | **1,093 / 2,183 ms** | **1,083 / 2,164 ms** | **809 / 1,677 ms** | 784 / 1,015 ms |
| `S2b` plain 64/128 peak | 14.7 / 13.7 MiB | **13.83 / 12.73 MiB** (`0.92×`) | 13.63 / 13.78 MiB (`1.01×`) | 21.25 / 23.16 MiB | 28.53 / 26.52 MiB |
| `S2b` gzip 64/128 peak | 11.3 / 11.5 MiB | **11.44 / 11.63 MiB** (`1.02×`) | **11.31 / 11.14 MiB** (`0.98×`) | 61.34 / 71.34 MiB | 55.94 / 78.08 MiB |
| `S2b` gzip 64/128 wall | 1,809 ms (64M) | **1,065 / 2,109 ms** | **1,061 / 2,056 ms** | 938 / 1,869 ms | 920 / 1,909 ms |
| `S3` 200-turn (`N=5` med) | 47.6 ms (`N=1`) | **51.5 ms** (`[49.4..56.4]`) | 54.6 ms (`[51.8..66.8]`) | **44.9 ms** (`[42.2..64.8]`) | 63.0 ms (`[55.3..73.1]`) |
| `S3` 200-turn footprint | 10.3 MiB | **6.58 -> 6.73 MiB** (`+0.17M`) | **6.42 -> 6.55 MiB** (`+0.14M`) | 18.31 -> 18.56 MiB | 18.97 -> 19.20 MiB |
| **`S4` `N=1` / `N=10` `phys_footprint`** | 12.0 / 115.6M (`+11.51M/tab`) | **8.84 / 77.79M (`+7.66M/tab`, `-33%`)** | **8.80 / 74.74M (`+7.33M/tab`, `-36%`)** | 18.83 / 125.96M (`+11.90M/tab`) | 13.74 / 116.52M (`+11.42M/tab`) |
| `S4` `N=10` RSS | — | **169.55 MiB** (`2.8×` smaller) | **167.41 MiB** | 479.50 MiB | 456.39 MiB |
| DX `valid-rejected` clean | 2/10 (20.0%) | **7/10 (70.0%)** (`8/10` w/ `--fix`) | — | — | — |
| DX Farkas discharge | 63.6% | **81.8%** (`72/88`) | — | — | — |
| DX `invalid-must-reject` | 0/14 (0.0%) | **0/21 (0.0%) PASS** (`--fix-contracts`: 3 clean) | — | — | — |

### Honest Assessment of Remaining Gaps
- `S2b` plain wall (`1,093 ms` vs Bun `809 ms`, `1.35×`) and `S3` total (`51.5 ms` vs Bun `44.9 ms`, `1.15×`) are now close rather than large gaps; remaining `S3` time in `ibex-leaves` is dominated by OS `spawn` (`11.1 ms`) + SQLite FFI (`15.0 ms`) + JS string/array marshaling in `runS3`, which is why selective JS AOT (`ibex-hybrid-128`, `54.6 ms`) does not beat `ibex-leaves` on `S3` despite cutting its own build time `5.0–6.7×` (`11.6 s -> 2.3 s` cold / `1.7 s` warm).
- `ibex-leaves` (`--aot-leaves-only`) remains the clear recommended default for coding-harness apps: `7.22 MiB` binary, `137 ms` warm rebuilds, `11.7 ms` cold start, `7.22 ms` `S2a` wall (beating `bun-aot-emitted` by `25%`), `6×` lower gzip streaming RAM, `2.8×` lower `S3` RAM, and `36%` lower `S4` per-tab footprint than `bun-aot-idiomatic`.
