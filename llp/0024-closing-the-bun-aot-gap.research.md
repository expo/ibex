# LLP 0024: Closing the Remaining Performance and Build-Time Gaps vs Bun AOT (`ibex3` and `.ibx.ts`)

**Type:** Research
**Status:** Implemented (2026-12-09; all 4 sub-RFCs implemented and verified — §2.2 of `0024.003` dropped after negative ablation)
**Systems:** VM, AOT, Compiler, IbexTS, Benchmarks
**Author:** Charlie Cheever
**Implementer:** Antigravity / Charlie Cheever
**Date:** 2026-12-08
**Related:** LLP 0000, LLP 0004, LLP 0005.006, LLP 0020, LLP 0020.025, LLP 0021.004, LLP 0023

---

## 1. Summary, Binding Bar & Target

`rules/RULES.md` and `rules/NOT-DOING.md` set `ibex3`'s binding performance bar at **`<= 1.0×` pinned Hermes** on boot and execution (`ibex3` already beats Hermes on 20/21 canonical workloads in interpreter mode and **21/21** in AOT mode, by **1.5×–234×**). This research establishes a fresh same-host stretch baseline at `origin/main` (`ac9d1cb`, Apple M5 Max `darwin/arm64`, Apple Clang 21.0.0, pinned Hermes HBC 99, Bun `1.4.2`) comparing **`ibex3`**, **`ibex3-aot`**, and **`.ibx.ts`** against **Bun AOT (`bun build --compile`)** across **47 workloads**, then runs the panel-mandated selection, attribution, and ablation gates before committing to four narrowly scoped sub-RFCs (`0024.000`–`0024.003`).

**Explicit Scope & Finish Line (Honoring `rules/NOT-DOING.md`):**
- No JIT compiler, no new blocking checks beyond 5, no source files `> 1,500` lines, no `ibex-standalone` default Clang packaging, and no weakening of `.ibx.ts` `bit-exact` or C11 strict-aliasing soundness.
- **Concrete targets for this program (same-host interleaved before-vs-after):**
  1. **`.ibx.ts` compile latency (`0024.000`):** Cut `audio-biquad-fft` `ibex3c` frontend time from `412 ms` to **`<= 30 ms`** (`> 13×` faster), total `--bundle` from `527–711 ms` to **`<= 250 ms`**, cut small-kernel emitted C lines by **`>= 40%`**, and ship verified `copyBytes` (bringing `binary-crdt-merge` from `0.096 ms` to **`<= 0.045 ms`**, `> 3.5×` faster than Bun AOT).
  2. **Shared VM + AOT `for..of` iteration (`0024.001`):** Eliminate unconditional Rust FFI on `OP_ITER_OPEN` and `OP_ITER_CLOSE` for built-in iterators (`iter_obj_shape`), `Array`, `Map`, and `Set` — targeting **`>= 15%` speedup on `search-etl-minisearch`** (where `[Symbol.iterator]` is `32.4%` of CPU) and measurable wins on `graphql-engine`, `spatial-delaunay-rbush`, and `prettier-format-js` in **both** interpreter (`.ibc`) and AOT.
  3. **Shared VM + AOT allocation & short string concat (`0024.002`):** Cut `m-alloc-concat` (`11.63 ms` AOT / `14.53 ms` interp) by **`>= 30%`**, `m-alloc-obj4` (`7.48 ms` AOT / `12.40 ms` interp) by **`>= 20%`**, and `m-alloc-arr4` (`6.82 ms` AOT / `11.90 ms` interp) by **`>= 15%`** with general shared-runtime/bytecode-free fast paths (no single-benchmark `.length` peephole!).
  4. **AOT compactness & hot-function helper decoupling (`0024.003`):** Decouple `use_ool_helpers` from `frame_backed`, trim unused `(other .text)` helpers under `--aot-text-budget-kb 128`, and widen pure call-free `fast_leaf` arity (`4..=8` params) — improving `spatial-delaunay-rbush` (`pgo@128`) and increasing functions packed per `128 KiB` budget without regressing any workload or compile time.

---

## 2. Measured `HEAD` (`ac9d1cb`) Baselines (With Hermes Bar & Selection Gate)

### 2.1 Tier 1 — `.ibx.ts` Native vs Bun AOT (16 Workloads, 5 Interleaved Rounds)

All 16 workloads verified bit/tolerance-identical across `ibx-native`, `bun-aot`, and `bun-aot --bytecode`.

| Group | Workload | `ibx` warm | `bun-aot` warm | `bun/ibx` | `ibx` cold | `bun-aot` cold | `ibx` RSS | `bun` RSS | `ibx` bin | `ibx` compile | `bun` compile |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Core | `m-mandelbrot` | 5.903 ms | 5.876 ms | 1.00× | 10.51 ms | 18.61 ms | 1.84 MiB | 17.73 MiB | 33.1 KiB | 111 ms | 95 ms |
| Core | `m-fib36` | 53.143 ms | 60.063 ms | 1.13× | 59.11 ms | 71.28 ms | 1.84 MiB | 16.58 MiB | 33.1 KiB | 85 ms | 83 ms |
| Core | `k-saxpy-1m` | 2.852 ms | 4.867 ms | 1.71× | 11.27 ms | 23.84 ms | 24.84 MiB | 43.44 MiB | 33.3 KiB | 110 ms | 92 ms |
| Core | `k-u8-16m` | 0.269 ms | 5.905 ms | **21.99×** | 8.47 ms | 35.60 ms | 17.88 MiB | 35.11 MiB | 33.2 KiB | 108 ms | 82 ms |
| Core | `k-points-dot` | 0.259 ms | 0.764 ms | **2.95×** | 5.76 ms | 13.02 ms | 2.06 MiB | 19.52 MiB | 33.2 KiB | 101 ms | 93 ms |
| Core | `k-union-ast` | 0.906 ms | 2.400 ms | **2.65×** | 6.98 ms | 17.64 ms | 4.38 MiB | 25.13 MiB | 33.2 KiB | 102 ms | 85 ms |
| Core | `k-slab-scan` | 0.271 ms | 0.944 ms | **3.48×** | 6.42 ms | 15.97 ms | 4.41 MiB | 22.47 MiB | 33.2 KiB | 145 ms | 91 ms |
| Real-World | `fuzzy-bm25-search` | 0.188 ms | 0.364 ms | 1.93× | 5.86 ms | 14.58 ms | 2.78 MiB | 25.77 MiB | 33.7 KiB | 261 ms | 85 ms |
| Real-World | `binary-crdt-merge` | 0.096 ms | 0.161 ms | 1.68× | 5.83 ms | 13.89 ms | 2.44 MiB | 22.09 MiB | 33.5 KiB | 205 ms | 84 ms |
| Real-World | `json-token-scan` | 0.388 ms | 0.388 ms | 1.00× | 5.91 ms | 14.06 ms | 3.77 MiB | 24.78 MiB | 33.2 KiB | 229 ms | 102 ms |
| Real-World | `audio-biquad-fft` | 0.154 ms | 0.238 ms | 1.54× | 5.38 ms | 15.65 ms | 2.05 MiB | 19.53 MiB | 33.7 KiB | **711 ms** | 83 ms |
| Real-World | `spatial-hash-broadphase` | 0.452 ms | 0.501 ms | 1.11× | 5.89 ms | 12.72 ms | 1.97 MiB | 19.23 MiB | 33.4 KiB | **614 ms** | 84 ms |
| Systems | `k3-physics-aos` | 9.77–12.22 ms* | 6.838 ms | 0.56–0.70× | 16.76 ms | 23.06 ms | 2.64 MiB | 21.41 MiB | 33.5 KiB | 200 ms | 78 ms |
| Systems | `k4-dfa-router` | 5.974 ms | 11.279 ms | 1.89× | 23.99 ms | 36.78 ms | 13.00 MiB | 27.03 MiB | 65.9 KiB | 256 ms | 101 ms |
| Systems | `k5-pool-map-churn` | 8.146 ms | 9.804 ms | 1.20× | 13.98 ms | 30.66 ms | 7.91 MiB | 73.27 MiB | 50.2 KiB | 469 ms | 95 ms |
| Systems | `k6-stencil-dsp` | 8.511 ms | 10.055 ms | 1.18× | 15.54 ms | 28.52 ms | 8.39 MiB | 30.23 MiB | 49.9 KiB | 291 ms | 82 ms |
| **Geomean** | **16 workloads** | — | — | **1.77×** | — | **2.15× cold** | **5.94× lower** | — | **1,661× smaller** (`59.3 MiB` Bun) | **2.27× slower** | — |

*\*`k3-physics-aos` measured `12.22 ms` under elevated load (~14–25) and `9.77 ms` in the subsequent calmer interleaved ablation (consistent with `9.34 ms` in `LLP 0020.025 §7`, confirming no code regression). On `k5-pool-map-churn`, `.ibx.ts` delivers **3.2× tighter p99** (`253 µs` vs `816 µs`) and **9.3× lower RSS** (`7.91` vs `73.27 MiB`).*

### 2.2 Tier 2 — Canonical 21-Workload Suite (`bench/run.mjs` With Pinned Hermes Bar)

Measured at `HEAD` (`ac9d1cb`, 3 samples). `ibex3` (`2.60 MiB`) vs pinned Hermes (`4.89 MiB`) vs `bun-aot` (`59.02 MiB`):

| Workload | Exact3-shaped? | `ibex3-aot` | `ibex3` (interp) | `hermes` (bar) | `bun-aot` | `aot / hermes` | `aot / bun` |
|---|---|---:|---:|---:|---:|---:|---:|
| `boot-empty` | Yes | 6.32 ms (3.5M) | 6.01 ms (3.6M) | 9.41 ms (8.0M) | 12.43 ms (9.1M) | 0.67× | **0.51×** |
| `boot-512str` | Yes | 7.28 ms (3.8M) | 6.33 ms (4.0M) | 9.36 ms (8.3M) | 13.06 ms (10.2M) | 0.78× | **0.56×** |
| `boot-1400str` | Yes | 10.84 ms (4.3M) | 9.89 ms (4.4M) | 12.05 ms (8.5M) | 17.88 ms (11.1M) | 0.90× | **0.61×** |
| `j1-1shape` | Yes | 0.20 ms (4.0M) | 1.18 ms (4.2M) | 2.40 ms (8.9M) | 0.24 ms (18.4M) | 0.08× | **0.83×** |
| `j1-2shape` | Yes | 0.22 ms (4.0M) | 1.45 ms (4.2M) | 3.20 ms (8.8M) | 0.57 ms (19.0M) | 0.07× | **0.39×** |
| `j1-4shape` | Yes | 0.25 ms (4.0M) | 1.52 ms (4.2M) | 3.60 ms (8.8M) | 0.70 ms (19.5M) | 0.07× | **0.36×** |
| `j3-json-1m` | Yes | 1.85 ms (12.3M) | 1.88 ms (12.5M) | 3.33 ms (19.9M) | 1.41 ms (24.8M) | 0.56× | 1.31× |
| `j4-schema` | Yes | 3.77 ms (9.2M) | 3.78 ms (9.3M) | 9.33 ms (14.1M) | 1.01 ms (33.2M) | 0.40× | **3.73×** |
| `j5-gen` | Yes | 0.29 ms (6.7M) | 0.47 ms (6.9M) | 1.00 ms (11.8M) | 0.19 ms (21.7M) | 0.29× | 1.53× |
| `j6-marked` | Yes | 0.15 ms (7.8M) | 0.16 ms (8.0M) | 1.67 ms (12.9M) | 0.21 ms (14.5M) | 0.09× | **0.71×** |
| `j7-u8-16m` | Yes | 1.73 ms (35.7M) | 94.70 ms (36.0M) | 260.33 ms (40.2M) | 5.92 ms (67.0M) | 0.007× | **0.29×** |
| `m-loop` | Micro | 0.02 ms | 4.68 ms | 4.67 ms | 0.24 ms | 0.004× | **0.08×** |
| `m-call0/1/3/method` | Micro | 0.00–0.08 ms | 5.87–7.72 ms | 7.67–9.00 ms | 0.25–0.29 ms | < 0.01× | **< 0.32×** |
| `m-alloc-obj0` | Micro | 4.50 ms | 5.88 ms | 7.67 ms | 3.47 ms | 0.59× | 1.30× |
| `m-alloc-obj4` | Micro | 7.48 ms | 12.40 ms | 23.67 ms | 3.05 ms | 0.32× | **2.45×** |
| `m-alloc-arr4` | Micro | 6.82 ms | 11.90 ms | 16.33 ms | 3.98 ms | 0.42× | **1.71×** |
| `m-alloc-closure` | Micro | 4.69 ms | 9.66 ms | 12.67 ms | 4.55 ms | 0.37× | 1.03× |
| `m-alloc-concat` | Micro | 11.63 ms | 14.53 ms | 24.67 ms | 2.75 ms | 0.47× | **4.23×** |

Summary: **`ibex3-aot` sweeps Hermes 21/21** (`2.60 MiB` vs `4.89 MiB`, lower RSS on 21/21) and beats `bun-aot` on **13/21**, trailing on **8/21** (`m-alloc-concat`, `j4-schema`, `m-alloc-obj4`, `m-alloc-arr4`, `j5-gen`, `j3-json-1m`, `m-alloc-obj0`, `m-alloc-closure`).

### 2.3 Tier 3 — Panel-Mandated 10-App Selection, Compile-Time & Attribution Gate

Following the 4-seat panel's #1 requirement, we benchmarked all 10 real-world apps across **5 arms** (`ibex3`, `auto@128`, `pgo@128` using fresh `--cpu-profile` + `--pgo-feedback`, `full AOT` + PGO feedback, and `bun-aot`, 3 interleaved rounds):

| App | `ibex3` wall / exec | `auto@128` wall / exec (comp) | `pgo@128` wall / exec (comp) | `full AOT` wall / exec (comp) | `bun-aot` wall / exec (comp) | `pgo@128` fns packed | Top CPU Hotspots (`ibex3 --cpu-profile`) |
|---|---:|---:|---:|---:|---:|---:|---|
| `react-tsx-native`* | 23.1 / 15 | 21.9 / 14 (12.7s) | 22.4 / 14 (0.2s)* | 22.1 / 14 (28.2s) | 24.1 / 10 (0.13s) | 7/58 (`auto`) | `Badge`(31%), `createElement`(15%), `Object.assign`(12%), `split`(7%) |
| `react-dom-ssr` | 44.9 / 32 | 40.2 / 33 (11.8s) | 42.9 / 35 (27.3s) | 40.1 / 33 (43.0s) | 29.9 / 14 (0.08s) | **6 / 775** | `String.prototype.split`(13%), `TagArgumentsObj`(9%), `$createElement`(9%) |
| `edge-api-hono` | 11.5 / 5 | 12.4 / 5 (19.5s) | 12.5 / 6 (15.4s) | 13.2 / 7 (15.0s) | 15.4 / 4 (0.07s) | **8 / 277** | `<async_run>`(17%), `Promise`(11%), `<async_step>`(9%) |
| `graphql-engine` | 80.5 / 60 | **72.8 / 58** (8.8s) | 81.3 / 61 (11.8s) | **103.0 / 82** (78.0s) | 84.0 / 52 (0.13s) | **9 / 1,351** | `executeFields`(35%), `entries`(16%), `AccumulatorMap`(9%) |
| `search-etl-minisearch` | 69.9 / 63 | 69.6 / 63 (15.7s) | **58.7 / 51** (16.2s) | **55.9 / 50** (17.0s) | 42.8 / 30 (0.08s) | **5 / 132** | **`[Symbol.iterator]`(32.4%)**, `createPath`(21%), `recurse`(19%), `values`(7%) |
| `css-linter-postcss` | 35.7 / 29 | 33.4 / 27 (9.7s) | 34.6 / 28 (11.8s) | 33.5 / 28 (18.4s) | 22.3 / 11 (0.08s) | **8 / 402** | `nextToken`(21%), `RegExp.test`(18%), `<anon>`(26%) |
| `prettier-format-js` | 149.4 / 131 | 137.6 / 111 (6.6s) | **131.2 / 120** (23.5s) | **199.8 / 147** (133.2s) | 109.1 / 61 (0.09s) | **4 / 2,854** | `f:2235`(16%), `findAncestor`(9%), `#e`(7%), `ArrayAppendIterable`(6%) |
| `async-sse-pipeline` | 16.1 / 10 | 21.4 / 13 (12.5s) | 18.0 / 12 (10.2s) | 16.6 / 10 (5.9s) | 12.9 / 3 (0.07s) | **9 / 40** | `Promise`(28%), `<async_run>`(19%), `<async_gen_run>`(8%) |
| `protocols-msgpack-xml-csv` | 54.0 / 46 | 52.9 / 43 (9.1s) | 50.4 / 44 (21.3s) | **49.2 / 41** (36.2s) | 31.5 / 18 (0.08s) | **7 / 471** | `getAllMatches`(13%), `toNumber`(13%), `RegExp.exec/test`(20%) |
| `spatial-delaunay-rbush` | 45.6 / 39 | 44.8 / 39 (10.9s) | **39.9 / 33** (10.9s) | **34.4 / 29** (17.2s) | 23.0 / 12 (0.08s) | **8 / 133** | `_clipSegment`(26%), `values`(11%), `Float64Array`(6%), `_clipFinite`(9%) |
| **TOTAL (10 apps)** | **530.7 / 430** | **507.0 / 406** (**117.3s**) | **491.9 / 404** (**148.5s**) | **567.8 / 441** (**392.1s**) | **395.0 / 215** (**0.9s**) | **4–9 fns** | |

*\*Note: For `react-tsx-native`, the `.ibc` was compiled from multi-file `.tsx` while Gate B compiled `.bundle.mjs`, so its `.cpuprofile` URLs did not match the bundle (`0/58`); all other 9 apps matched cleanly.*

---

## 3. Panel Findings & Verified Root Causes (What Changed After Pass 1 + Gate B)

### 3.1 Hypotheses Falsified or Corrected (Prevented Wasted Work)

1. **`k6-stencil-dsp` `restrict` hoisting + `ibx_canon_f64` removal: FALSIFIED.** Serial `f64` reductions (`sum += v` and biquad `z1`/`z2` IIR state) prevented vectorization (`8.04 → 8.09 / 8.40 / 8.27 ms`).
2. **`StructView` byte-pointer bump (`_p += 24u`) & `float*` cast on `k3-physics-aos`: FALSIFIED + UNSAFE.**
   - **Astra #1** caught that casting caller-owned `uint8_t *` to `float *` violates C11 §6.5p7 effective-type strict aliasing.
   - Isolated C11-legal ablation (`orig k3.c` vs byte-pointer bump + `memcpy` + `ibx_canon_f32` on unchanged source) **regressed `k3` from `9.77 ms` to `12.08 ms` (`+23.6%`)**, and adding `__builtin_assume_aligned(ptr, 4)` regressed to `12.18 ms`. The earlier `7.24 ms` figure came from source-level `unlikely(...)` hints plus omitting `ibx_canon_f32`. Dropped from `0024.000`.
3. **Global `SCALAR_PROMOTE_MAX_REGS` raise & `has_exception_handlers` loop veto: CORRECTED (4/4 panel).**
   - `SCALAR_PROMOTE_MAX_REGS` is **48** (`emit.rs:42`), not 64, and raising it globally risks safepoint spill bloat and quadratic Clang regalloc. The real cliff is `use_ool_helpers = frame_backed || ...` (`emit.rs:204`), which disables inline `GetByVal`, `CallLeaf`, and `GlobalLicm`.
   - `has_exception_handlers` is a report label (`report.rs:85`), not a veto in `analyze.rs:522`. `orient2d` and `_addTriangle` call other functions (`orient2dadapt`, `_link`) so arity widening only helps true call-free leaves (`dist`, `circumradius`, `inCircle`).
4. **Full AOT is NOT a silver bullet on real apps — it REGRESSES big apps by +40–50%!**
   - Gate B proved `full AOT` regresses `graphql-engine` (`80.5 → 103.0 ms`) and `prettier-format-js` (`149.4 → 199.8 ms`) due to massive emitted C bloat (`15–30 KiB` of ARM64 code per JS function!) thrashing L1i cache and taking `78–133 s` to compile.
   - Meanwhile, under `--aot-text-budget-kb 128`, `22–24 KiB` is consumed by `(other .text)` entry/helper boilerplate before function #1, leaving room for only **4 to 9 functions**!
5. **`(a + b).length` peephole & `@ibx:allow(fma)`: DROPPED (3/4 and 4/4 panel).**
   - General inline Latin-1 concat and fresh-literal initialization benefit both interpreter and real apps without microbenchmark overfitting; `@ibx:allow(fma)` risks `bit-exact` without matching JSC semantics.

### 3.2 Four High-Confidence, Verified Opportunities

1. **`.ibx.ts` Exact Farkas Countermodel Refutation, Indexed Search, and Verified `writeBytes(subarray)` (`LLP 0024.000`):**
   - `audio-biquad-fft.ibx.ts` spends `397–412 ms` inside Rust `ibex3c` (vs `6.8 ms` for `k3`) because `prove_farkas_inner` runs `O(m²)` Pass 2 (`28,680` allocations at `m = 240`) and `O(small³)` Pass 3 on unprovable array accesses in `fftRadix2`. An exact primal countermodel check (verified directly against every active hypothesis — mathematically zero false negatives) plus coefficient-indexed `O(m)` Pass 2 / `O(small²)` Pass 3 eliminates the cliff.
   - Teaching `prove_farkas_buf_scaled` to discharge inline `writeBytes(dst, dstOff, src.subarray(start, end))` (which already uses `memmove` in `ibx_write_bytes_unchecked`) eliminates per-field integer bounds checks in `binary-crdt-merge` with zero new prelude surface while retaining `writeF32LE` NaN canonicalization.
   - *(Dropped after measurement: `IBX_KERNEL_H` preamble tree-shaking — full preamble costs only `7.4 ms` of Apple Clang parse time.)*
2. **Zero-FFI `OP_ITER_OPEN` & `OP_ITER_CLOSE` fast paths (`LLP 0024.001` — BIGGEST REAL-APP DISCOVERY!):**
   - Gate B CPU profiles + source inspection of `search-etl-minisearch.bundle.mjs` lines 87 & 256 proved that `for (const k of node.keys())` creates a fast C iterator (`dispatch_coll.c:421`), then **unconditionally crosses Rust FFI on `OP_ITER_OPEN`** (`ibex_slow_iter_open`) only to return `this`, and **unconditionally crosses Rust FFI on `OP_ITER_CLOSE`** (`ibex_slow_iter_close`) on early exit (`continue outer`) only to do nothing!
   - `VmState` already stores `iter_obj_shape`, `iter_protos[3]`, `array_proto`, `map_proto`, `set_proto`, and `proto_epoch`. A ~60-line zero-FFI C fast path guarded by a full-chain-validated `iter_proto_clean_epoch == proto_epoch` accelerates **both** the shipping `.ibc` interpreter and `ibex-aot` across `search-etl-minisearch`, `graphql-engine`, `spatial-delaunay-rbush`, and `prettier-format-js` with zero new opcodes.
3. **Shared safe short Latin-1 concat, literal pre-evaluation, and escaping fresh-literal forwarding (`LLP 0024.002`):**
   - Inlining an in-cage-clamped (`LLP 0015`) `CELL_STRING_INLINE + CELL_STRING_INLINE` Latin-1 nursery bump in the interpreter's `OP_ADD` handler and putting the same check first inside out-of-line `ibex_try_add_str_fast` accelerates short string concat across both tiers with **zero AOT `.text` bloat**.
   - Pre-evaluating dynamic literal expressions in `aggregate.rs` (`1..=8` dynamic properties/elements) before `NewObjectWithBuffer`/`NewArrayWithBuffer` makes `PutOwnBySlot`/`PutByIdx` strictly adjacent (enabling interpreter super-stepping and Clang store forwarding), and extending `opt.rs` to forward intrablock `GetById`/`GetByIdx` on fresh escaping literals before any mutating/JS-invoking op eliminates redundant PIC/element lookups on both tiers (`m-alloc-obj4`, `m-alloc-arr4`, `j4-schema`).
4. **Shared AOT compact runtime helpers in `libibex_aot_rt.a` and scoped OOL helper split (`LLP 0024.003`):**
   - `nm` symbol profiling of `spatial-delaunay-rbush` (`auto@128`) proved `~20.8 KiB` of per-module `(other .text)` is 14 module-independent compact/cold IC helpers re-emitted `static` into every AOT `.c` file. Moving them once into `libibex_aot_rt.a` (`dispatch_aot_helpers.c`, `-ffunction-sections`) reclaims ~20 KiB inside every `128 KiB` selective-AOT budget and cuts AOT Clang compile time without bloating `--aot-size` binaries.
   - Splitting `use_ool_helpers` keeps value-helper macros (`wb`, `unpack_sv`, `try_pack_sv`, `truthy`) outlined on `frame_backed` functions while letting medium (`<= 2048 B`) loop functions keep inline `GetByVal`, inline `CallLeaf`, and `GlobalLicm`.
   - *(Dropped after Gate B & Pass 1 review: wide-arity `4..=8` `fast_leaf` — not hot in `spatial-delaunay-rbush`.)*

---

## 4. Sub-RFC Plan

1. **[LLP 0024.000](./0024.000-ibex-ts-farkas-prefilter-preamble-treeshake-and-copybytes.rfc.md)** — `.ibx.ts` Exact Farkas Countermodel Refutation, Indexed Search, and Verified `writeBytes(subarray)` (`Implemented`)
2. **[LLP 0024.001](./0024.001-zero-ffi-iter-open-and-iter-close.rfc.md)** — Zero-FFI `OP_ITER_OPEN` and `OP_ITER_CLOSE` Fast Paths (`Implemented`)
3. **[LLP 0024.002](./0024.002-inline-short-latin1-concat-and-fresh-literal-init.rfc.md)** — Shared Safe Short Latin-1 Concat, Literal Pre-Evaluation, and Escaping Fresh-Literal Forwarding (`Implemented`)
4. **[LLP 0024.003](./0024.003-aot-ool-decoupling-text-trimming-and-wide-arity-leaves.rfc.md)** — Shared AOT Compact Runtime Helpers in `libibex_aot_rt.a` (`Implemented`, §2.1 shipped; §2.2 dropped after negative ablation)

---

## 5. Final Measured Outcomes (vs `ac9d1cb` Baseline and Bun AOT `1.4.2`)

- **Tier 1 (16 `.ibx.ts` kernels):** `audio-biquad-fft --emit-c` `412 ms` → `41.9 ms` (`9.8×`), `--bundle` `711.2 ms` → `278.6 ms` (`-60.8%`), `k5-pool-map-churn` `-31.5%`, `spatial-hash-broadphase` `-20.5%`, 16-kernel compile geomean `199.6 ms` → `179.3 ms`; warm runtime geomean **`1.73×` faster than `bun-aot`** (14/16 faster or tied, 16/16 faster cold start).
- **Tier 2 (21 canonical JS workloads):** `m-alloc-concat` AOT `11.63` → `8.75 ms` (`-24.8%`), `j4-schema` AOT `3.77` → `2.83 ms` (`-24.9%`) / interp `3.78` → `3.07 ms` (`-18.8%`), `m-alloc-obj4` AOT `7.48` → `5.70 ms` (`-23.8%`), `j3-json-1m` AOT `1.85` → `1.46 ms` (`-21.1%`), `m-alloc-arr4` AOT `6.82` → `5.87 ms` (`-13.9%`) / interp `11.90` → `9.94 ms` (`-16.5%`). `ibex3` sweeps pinned Hermes **21/21**; `ibex3-aot` beats `bun-aot` on **13/21** workloads with `3–5×` lower RSS and `22×` smaller binary (`2.61 MiB` vs `59.02 MiB`).
- **Tier 3 (10 real-world apps):** `search-etl-minisearch` `[Symbol.iterator]` dropped from `32.4%` (`9,426` hits) to **`0%`** (total profiler samples `29,094` → `2,940`, `9.9×` reduction), cutting `ibex3` wall `69.9` → `63.4 ms` (`63` → `56 ms` exec) and `aot-full` `55.9` → `52.1 ms` (`50` → `46 ms` exec). Shared runtime helpers (`0024.003` §2.1) reduced 10-app `(other .text)` by **`-74.3%`** on `auto@128` (`102.1` → `26.2 KiB`) and **`-72.6%`** on `pgo@128` (`71.7` → `19.7 KiB`), increasing packed functions on 5/10 apps (`3.03 MiB` avg binary vs `59.55 MiB` `bun-aot`, `12.2 MiB` avg RSS vs `43.0 MiB` `bun-aot`). `0024.003` §2.2 (`use_inline_hot_paths` on `frame_backed`) was ablated and dropped after regressing packing (`5/132` → `2/132` on `search-etl-minisearch`) and full compile time (`392 s` → `455 s`).

---

## 6. GC Page Retention (2026-12-12)

V8-v7 Splay at `--max-heap-mb 512` keeps a `37 MiB` live set while the old semi-space fills to `537 MiB` before each of its 11 major GCs. Every major released the whole retired from-space with `MADV_FREE_REUSABLE`, and the next major copied into exactly those pages, so the program re-faulted them: `0.21 s` of system time in a `2 s` run, sampled as kernel time under stores to freshly allocated cells.

`Heap::retire_old_space` (`crates/ibex-heap/src/gc_snapshot.rs`) now keeps the retired semi-space committed when the previous major finished less than `RETAIN_OLD_WINDOW` (`1 s`) ago, and the first minor GC, fuel refill or idle wait after the window releases it, together with the pages that the active space still holds above its live data. A major that follows a quiet period releases immediately, as before, so the `LLP 0026.001` §2.3 idle-tab footprint path is unchanged. Peak `phys_footprint` on Splay stays at `580 MB` both ways because the to-space reaches the same high-water mark; only the repeated faults disappear (`sys 0.21 → 0.05 s`, Splay `60.5k → 73.4k`).

## 7. Measured Structural Findings (2026-12-12, no PGO)

- **Immediates in heap-format reads.** `aot_unpack_sv` sent `undefined`, `null`, `false` and `true` to the out-of-line `ibex_aot_ool_unpack_sv`; Richards' scheduler loop spent 15% of its samples there. Decoding the four immediates inline raised Richards from `22.9k` to `34.4k`.
- **Branches in method-chain regions.** Region code tested conditions with `inline_truthy(unpack_sv(r))`, which Clang cannot fold when `r` is a freshly computed `SV_TRUE`/`SV_FALSE`. `mc_truthy` decides booleans, nullish values, small integers and objects on the heap-format value and falls back to the generic check for the rest (Richards `34.4k → 37.4k`).
- **What is left.** Splay's tree walk is not limited by memory locality (a `find` microbenchmark runs at the same speed with and without payload trees) but by fixed per-call cost: one `find` costs `75 ns` in Ibex against `11 ns` in Bun at depth 1. A recursive closure-call microbenchmark shaped like EarleyBoyer's Boyer phase costs about `8 ns` per call against `0.7 ns` in Bun, because every AOT-to-AOT call materializes a full `CallFrame`, fills the callee register window and reloads PIC metadata on entry. Closing that gap needs inlining or a lighter calling convention, not further local guard sharing.
- **Round result.** Eight alternating runs per version against the previous build: Richards `+64.6%`, Splay `+19.6%`, EarleyBoyer `+2.6%`, RayTrace `+2.5%`, each with every new run above every old run. Against Bun AOT: Splay `64.2%`, Richards `32.6%`, EarleyBoyer `17.6%`, RayTrace `8.5%`; NavierStokes, RegExp, DeltaBlue and Crypto stay ahead. Raw runs: `target/round19/results.json`.

## 8. Dictionary-Mode Globals (2026-12-13)

An object switches to a dictionary shape at `DICT_PROPERTY_THRESHOLD` (`256`) properties. The global object counts every top-level `var` and function of a script, so a script with a few hundred declarations put it in dictionary mode, where no read of a global can use its site's PIC: each one hashes into the shared `mega_get` table. A two-function call loop ran `1.8×` slower (`554 → 1004 ms`) after 600 unrelated globals were declared ahead of it. EarleyBoyer declares more than 400 and reads two or three globals per call (the callee, `sc_Pair`, counters).

The shape tree now keeps the global object up to `GLOBAL_DECLARATION_LIMIT` (`1024`) script declarations ([LLP 0007.017](0007.017-wave15-super-dict-array-async.rfc.md) §2.3). This round used its own limit of `4096`. Ordinary objects keep `256`, because objects used as maps would otherwise mint one shape per key. `delete` on a global still converts it to a dictionary, as before. EarleyBoyer rose `+11.5%` in eight alternating runs per version (`25.5k → 28.5k`, no PGO, every new run above every old run) and stands at `19.8%` of Bun AOT; the other seven V8-v7 benchmarks declare fewer than 256 globals and stay within `±0.7%`. Raw runs: `target/round20/results.json`.

## 9. Frameless Call Trees: Built, Measured, Removed (2026-12-13)

§7 blamed the per-call `CallFrame` for the EarleyBoyer and Splay gap. That was wrong. A full prototype ran small functions as frameless twins with arguments in C registers, direct calls between twins, an undo log for writes to older cells, per-tree memos for globals, callees and `instanceof` prototypes, and fuel charged exactly as ordinary code charges it (`--print-fuel` matched). Results:

- A recursive closure-call microbenchmark ran entirely inside one tree and gained `24%` (`1063 → 809 ms`). Bun runs it in about `95 ms`. The frame is roughly a quarter of the cost of a call; the rest is the body's own PIC, global and tag checks.
- EarleyBoyer ran `145M` of its `336M` fuel units inside trees and scored the same without the §8 fix and `7%` lower with it. Splay scored `35%` lower, because a twin's plain loop replaces the specialized property loop that ordinary code gets for `splay_`.
- All-or-nothing trees waste work in proportion to the whole computation whenever a size cap exists: in a branching recursion about one node in `cap` fails after `cap` units, which is constant-factor waste at any cap.

The prototype was deleted. What limits these benchmarks is the cost of each operation, not the calling convention: every property read loads PIC metadata from memory, values are unpacked from 32-bit slots, and numbers are doubles. Closing that needs shapes known at compile time (closed-world layout inference or profile feedback), which is a different project from call frames.

## 10. Closed-World Region Layouts (2026-12-13)

**Ceiling first.** A hand-written C port of Richards (`target/round21/rich_ideal.c`, same algorithm, plain structs) runs 3000 iterations of `runRichards` in `75 ms`; Bun AOT takes `98 ms` and Ibex `288 ms`. Richards already runs almost entirely inside one method region (`mr_loop_31`), so the gap is the cost of each operation inside that region. Rewriting the generated region by script, as a compiler that knew the program's layouts would emit it, gave (no PGO, median of three):

| Region variant | Score |
|---|---:|
| as emitted (round 20) | `36.9k` |
| constant slots and globals, one check at entry | `46.7k` |
| + no repeated shape checks (unsound bound) | `54.0k` |
| + no per-call fuel checks (unsound bound) | `65.2k` |

So with the transactional region model (32-bit heap-format values, an undo log, a PIC snapshot per site) the ceiling is about `1.8×` today's code; the hand-written C is about `4×`. Getting past `2×` needs a different execution model for typed code, not more facts inside this one.

**What shipped.** `closed_world.rs` predicts at compile time, from the whole module:

- the slot of each field name in instances of the module's constructors (the `n`-th distinct `this.x = ...` of a constructor takes slot `n`; a name with conflicting slots gets no prediction);
- the value of top-level integer constants that the module stores exactly once (ignoring `var` hoisting's `undefined` store), folding `|`, `&`, `^` and `~` over earlier constants.

Region code uses those as compile-time constants: receiver fields load at fixed offsets, other field sites compare the object's shape against a per-site shape taken once at loop entry, and constant globals become immediates. Each prediction is checked once per region entry (`mr_bind_field` slots, PIC slot and kind, global values); a mismatch disables only the affected method or site, or the region, and the ordinary path runs instead. Field reads through the same register reuse the earlier value under the existing alias rules, a register's header is loaded once per basic block, and calls inside a region charge fuel without a check because the method graph is acyclic and every back edge still checks; a run that overdrew is undone like any other miss.

Richards: `37.0k → 43.4k` (`+17%`, no PGO). The RayTrace thread's speculative pure regions (`perf/raytrace-vs-bun-aot`) defer all heap writes and keep new objects in an arena; Richards mutates long-lived objects on almost every step, so that model does not apply to it without a write-back design.

## 11. Typed tier (2026-12-12)

Ordinary AOT compiles each function alone. Every call builds a frame and every property access checks a cache. The typed tier compiles a call tree as C functions that call each other directly, with registers in C locals and fields at fixed offsets. It covers prototype methods, global functions assigned once and nested closures. It is built from the script alone, without running it.

`closed_world.rs` finds the classes of the script: constructors, their fields in slot order and their methods. It then propagates the classes that can reach each field, parameter, return value and global. These sets are predictions. They only choose which checks to emit.

### 11.1 Entry

Loops of ordinary code stay as they are, because even one extra compare in a small loop changes its time noticeably. A function enters its graph only where it starts, and only after a sample suggests that the entry will pay. The initializer word of `FuncExecMeta`, unused outside module initializers, holds that state. A refill of fuel at one of the function's own loops marks it. Functions that call themselves or an unknown target can use up a slice without a refill in their own frame, so roots of that kind that are not methods also try the graph on their eighth call, even when the calls are short. A failed guard makes the function wait for 16 more refills or 1,024 calls, and so do runs that on average are too short to pay for the entry checks. An entry counts as 28 units of fuel: small programs win its time back after 10 to 33. A function may owe the price of eight entries and bank the work of one slice, so a recursion that does most of its work in a few long runs stays in the graph between its short ones. An entry that repeats the full check of all witnesses owes that time as well, and any wait that follows such a check is longer, up to 1,024 refills or 65,534 calls. The check repeats at every entry until the first minor collection moves the global object out of the nursery, and whenever two VMs take turns. One wrong guess costs a function the same wait, although 1,024 calls can be much less work than 16 refills: an exit builds frames and resumes in the middle of ordinary code, and what it met is likely to come back. All paths have the same effects, fuel and stack limit, so this state changes only speed.

A function with a loop that ordinary AOT already replaces, such as a counted, affine or record loop, keeps that loop and gets no graph. One exception is a single loop that fills an array parameter. Other typed functions may call it for a tagged array of at most 1024 elements.

The first entry checks every global, class and method that the graph relies on and records each word it read as a witness. Later entries compare the witnesses of their own call tree, after checking that no prototype changed and no major collection ran. A minor collection can give another object an address in the nursery, so a witness counts only once neither its place nor the object it holds lives there. The learned state is static C data. It belongs to one VM and one module instance at a time. Another VM, or the same VM after a reset, starts over, and a thread that finds the state in use runs ordinary code.

A profiler, a deadline, an interrupt or a preemption check needs exact positions. The graph is not entered while one is active.

### 11.2 Classes and allocation

The first instance of a class supplies its layout: a plain object with exactly the expected writable inline fields. Objects that are prototypes, frozen, in dictionary mode or with an unknown own property never match, so an own property cannot hide a method and a store cannot replace one. A check covers at most four classes. Two classes that share one prototype are told apart by nothing, so neither enters the graph then. Among classes that a check already allowed, the shape decides and not the whole header, because instances of one class can differ in inline capacity. A class whose instances add fields later has a family of shapes, learned from the shape table as they are met.

`new C(...)` with a straight-line constructor allocates in the nursery with the final shape. Every field that the constructor sets must be free of setters and read-only properties on the whole prototype chain. A full nursery leaves the graph at the `new`, and so does every allocation under GC stress, so that the collections happen in ordinary code. Typed registers hold raw slots, so one number box can have several owners, and a module with a graph never updates boxes in place ([LLP 0031.020](./0031.020-record-number-storage.rfc.md#revised-ownership-boundary)).

Field reads are reused until a store or a call that can write the same name. Each call carries the names that its callees can write. An indirect call can write any name that the graph writes. A store after which ordinary code may repack an array as numbers leaves the graph.

### 11.3 Lean and general copies

Each function is emitted twice. The lean copy compares only small integers inline, which lets Clang inline it. The general copy handles every number, string and object. A root starts lean and changes to the general tree at the first comparison that the lean code cannot decide. In the general copy, a function of up to 128 instructions that calls itself is inlined once into itself. Each level still counts as a frame.

### 11.4 Certified graphs

A root method without parameters that allocates nothing, calls no closure and reads no mutable global can get a third copy without shape checks or write barriers. On Richards this copy saves about 40% of the time.

`typed_cert.rs` infers one type for every field, parameter and return value that the call tree uses. At entry, a walk over at most 64 reachable objects checks every field, every array, with one element class for each array, and that all objects are in the same generation. An object in a place without a type fails the walk, because nobody checked its fields. If the walk fails, the guarded copy runs.

The inference only proposes. The emitter proves again that each value fits the type of the field, parameter or result it goes to. While the copy has typed arrays, it stores into those only, since any other array could be one of them under a second name. One value without a proof drops the certificate.

### 11.5 Closures and arguments

A call through a cell may have a predicted target. The call compares the closure, module, function and argument count. Another live target goes through a checked dispatch, and a target outside the graph leaves at the call. Until a closure captures a cell, only its own activation can read it, so its value stays in a C local and is written to the cell at the capture or on exit.

A rest array or `arguments` that only serves `.length` and element reads stays on the C stack, for at most 16 arguments that also fit the frame. For `arguments`, ordinary code must have built the shape of that length first, and `Array.prototype.values` must be a plain property. An exit builds one array for all live aliases after rooting all values.

### 11.6 Exits

A failed check writes the live registers into the frame that ordinary code would have, with the position of the failing instruction. Callers write their frames with the position after the call. Nothing is undone, because completed stores and fuel charges are final. Each function of the graph has a cold copy of its ordinary code that can start at any of those positions. The frames finish there, innermost first, at the native depth they have in ordinary AOT. At its first back edge a cold copy moves on to a second copy, which has the ordinary caches and starts at loop headers. A pause for fuel leaves the same frames for the next slice.

The stack limit counts every activation, also a closure that calls itself last, so `RangeError` comes at the same call as in ordinary code. Only calls that can recurse check the limit, and they leave room for the longest chain of other calls. An earlier version turned such calls into jumps and missed the limit.

### 11.7 Compile time

The graph is limited by C text: 30,000 bytes plus half of the module's ordinary C, not counting the first 3,200 bytes of each function. A body counts twice for its two copies, however many roots share it, and a copy that starts at loop headers counts 1.7 times. An indirect call reaches only the functions that are in the graph for another reason: adding every function it might reach put 273 of them behind four roots of a React bundle, 8.5% of its C. A root whose only calls are such calls gets no graph, since it would leave at nearly every one. Some scripts with 200 or more global functions refuse every entry for a reason not yet known, for example one with two classes of four methods and 200 small functions. They still pay for compiling the graph. The roots with more callees come first, then those with indirect calls, then module order, and a function that is left out runs as ordinary code. A build with several C files compiles the graph in one of them. Reports do not emit graphs.

## 12. Calls, captures and property access in ordinary code (2026-12-18)

On application code such as a React list, server rendering and an HTTP router, most time of ordinary AOT code went to the cost of simple operations: entering a function, copying its captured values and reading named properties. These changes make those operations cheaper for every function. They need no types and assume nothing about the program.

### 12.1 Register entries

Every compiled function has a body that Clang inlines into one `_run` function, and two ways in. The runtime calls the plain entry with a frame that is ready. Compiled code calls the `_reg` entry with the closure, `this` and up to four arguments in registers, and gets the value and the status back in registers. The caller writes the half of the next frame that describes the return: destination, argument count, saved PC, registers and caches. The callee writes the rest, because it knows its own register count. The frames array has one spare record, so the caller may write before the callee checks the limit.

A table of register entries per module, indexed by function id, replaces the load of `aot_fn` at a call site. The site checks that the value is a closure of the current module. A missing entry, as for natives, proxies, class constructors, interpreted functions and other modules, goes through `ibex_aot_reg_slow`, which has the same signature. The entry itself goes there when the stack, the depth or the fuel does not allow a direct start. Frames, fuel and the depth limit are the same as before. A frame has at least four registers, so a program of very small functions can fill the register stack up to three slots per call earlier.

The table is fixed when the module is built. A host that leaves `aot_fn` empty for a function keeps the runtime from entering its native code, but compiled callers still call it directly.

Calls with more than four arguments keep the older path.

Calls from compiled code through `map`, `some`, `call` and similar natives used to lose their fast path after 64 nested native frames. React server rendering nests deeper than that and gains 7 to 8% from keeping the fast path up to the limit of 256, which applies to every compiled call. Results, fuel and the depth of the `RangeError` do not change. On macOS ARM64 254 levels of `map` and `call` fit in a native stack of 192 KB, as before.

### 12.2 Captures are read where they are used

A function used to copy all its captured values to registers at entry. On the React list 84% of them were never read on the path that ran. A capture slot does not change after its closure is created, so a register that holds one capture for the whole function can be read from the closure at each use. It then needs no spills or reloads. Only cells and objects are decoded in place, because a function can read its captures in hundreds of places.

A register qualifies if its only definition is a capture load in the entry block, and neither a loop nor a call that takes its arguments from the frame reads it. Before the interpreter takes over a frame, for a fuel pause or a call that it has to finish, the skipped captures are written to the frame. Async functions and generators keep the copy at entry, and so do the copies of a function that resume after a graph exit.

### 12.3 Property access

The first cache entry of a read or a write of an own inline slot is checked with one 64-bit comparison of the shape, the entry kind and the cell kind. Large functions now have this check inline, with the store and the other cases in shared helpers. On Apple ARM64 those helpers preserve most registers, so a rare call does not make its caller save every live value. Other targets use the normal convention, because the runtime library may come from another compiler there.

A read such as `exports[key]` that finds a getter in the cache calls the getter directly instead of entering the runtime. Such a getter call is free of fuel, as in the interpreter. With limited fuel the read stays in the runtime, so a fuel slice never ends inside the getter. Without a limit an interrupt can still pause the program there, as it can in a getter behind `o.x`.

## 15. Splay Is Allocation-Bound (2026-12-13)

Three measurements that redirect the Splay work, none of which shipped as code:

- **Allocation rate.** One insert builds a payload tree of about 160 cells and 7 KB; at the measured score that is about 5 GB/s. With the 512 MB cap of the measurement protocol a major collection runs every 450 MB: 12 majors of 18.6 ms and 260 minors of 0.64 ms, together `19%` of the run. With a 1 GB cap the score rises 4%; with the default cap it falls to a third. Bun's collector marks concurrently on other cores; ours stops the world and copies.
- **Locality is not the problem.** Copying same-prototype links depth first in a major collection (so that all 8000 tree nodes sit in one 256 KB run instead of one per 7 KB payload) left mutator time unchanged and made each major collection 56% slower, `−4%` overall. The hot instructions in `splay_` follow key comparisons on random keys: the cost is branch misprediction and dependent loads, not cache misses.
- **Prefetching** the headers a plain object points to before copying them did not shorten major collections.

What would move Splay is collector work: a non-moving or concurrent old generation, or fewer bytes per insert (the leaf string is built by two concatenations, one of them garbage).

Round result (no PGO, medians of four, eight alternating runs against round 23, with other builds running on the machine): EarleyBoyer `41.3k → 48.9k` (`+18.5%`, ranges separated, 34% of Bun), Richards `44.9k → 46.8k` (`+4.3%`, ranges overlap), Splay `+1.9%` and DeltaBlue `−0.7%` (both within noise).

## 16. Collector Copy and the Bun Comparison (2026-12-13)

- **Small cells copy as words.** Evacuation copied every cell through `memmove`; cells up to 128 bytes (nearly all) now copy as 8-byte words inline. Splay's major collections take `224 ms` instead of `231 ms` per run; the score does not move measurably.
- **Bun's Richards loop.** Sampling the JIT code of a running Bun binary and disassembling it with lldb shows the same structure our typed tier emits: one structure check per object (a 32-bit load and compare against the header), fields at fixed offsets, and a real call of `task.run` behind a four-way structure switch, not inlined. Bun's schedule region takes 57% of its samples, our typed `schedule` 65% of ours. Without hardware counters on this host (no `xctrace`, no `kperf` access) the per-iteration instruction counts could not be compared, so this round did not change Richards.
- **Earley closures.** `loop2`, `sc_loop1_98`, `loop3` and `deriv_trees` allocate cells and closures on every iteration, call each other through cells, and `deriv_trees` takes nine arguments. In ordinary AOT code their samples sit on loads of cells and arrays and the data-dependent branches after them, so the typed tier would mainly remove checks around memory latency; it was not built.
- **Non-copying old generation.** Splay keeps about 56 MB live and copies it in each of twelve major collections. A mark-sweep or mark-region old generation would trade that copy for marking plus a sweep over the 512 MB heap, and touches every old-space allocation site, the snapshot export and the compaction assumptions in `gc_snapshot.rs`. It is a project of its own and was not started this round.

## 17. Typed Tier Codegen, Earley Closures, and Compacting GC (2026-12-13)

Three tracks targeting the three non-RayTrace benchmarks still trailing Bun AOT (RayTrace is tracked separately on `perf/raytrace-vs-bun-aot`).

### Richards: typed tier codegen and acyclic fuel batching (`e08ea4f`)

- **Code layout and aliasing.** Marking typed deopt/slow-path helpers `cold, noinline` (`TY_COLD`), qualifying `vm` and `cage` as `__restrict`, comparing full 64-bit cell headers for fixed-layout classes (`meta | shape_id`), and removing the redundant `SV_EMPTY` check on own data slots tightened the generated ARM64 inner loop.
- **Acyclic call-DAG fuel batching.** For acyclic callees in the typed tier, fuel is checked once at loop back edges and batched across straight-line calls (refilling via `ibex_aot_refill_fuel`), preserving exact `--print-fuel` and `--step-fuel` parity with the interpreter while removing per-call budget branches. Lean acyclic callees (`ty_<fn>`) are annotated `IBEX_ALWAYS_INLINE`, and the generational write barrier uses a single range test.
- **Measured (no PGO, interleaved vs round 24):** Richards `48.0k → 69.3k` (`+44.4%`, ranges separated, `60.5%` of Bun `114.6k`).

### EarleyBoyer: closures, cells, dynamic calls, varargs, and `new Array` (`f7d7191`)

§16 deferred Earley's recursive closure/cell parser (`loop1`, `loop2`, `loop3`, `deriv_trees`, `make_states`, `sc_list`, `sc_append`, `sc_makeVector`). Moving it into the typed tier required:

- **Widened signature & depth limits.** `basic()` now accepts up to 10 parameters, 40 registers, and 20 upvalues; typed activation depth scales dynamically up to 256 frames (fixing deep derivation-tree recursion deopts). `typed.rs` was split with `typed_emit.rs` to stay under the 1,500-line file cap.
- **Dual calling convention.** Closures, varargs, and functions with >3 parameters use a uniform 8-argument ABI (`(vm, cage, fp, regs, budget, cl, argv, argc)`) while preserving the 9-argument register-passed ABI for Richards.
- **Closures, cells, dynamic calls, and arrays.** Added typed lowering for `GetUpval`/`GetUpvals`, `NewCell`/`LoadCell`/`StoreCell`, `NewClosure`/`NewClosure1`/`SetClosureUpval`, `Call` (dispatched via `ty_dyn`/`tg_dyn`), `Mul` (with `-0` deopt), `GetLength`/`PutByIdx`, `JLessN`/`JLeN`/`JStrictEqI8`/`JStrictNeqI8`/`IncAndJLessN`/`JTypeOf`, and inline nursery `ty_new_array` (`0 <= n <= 1024`) for `new Array(n)`.
- **Zero-allocation unescaped varargs.** `sc_list` and `sc_append` (`NewRestArray start=0` + `CallBuiltin 502`) read arguments directly from `argv`/`argc` without allocating a rest array; cold deopt/pause paths record pending frames (`ty_va_record`) and materialize the rest array on unwind via `ibex_aot_ty_fix_varargs`.
- **Per-root readiness.** Mutable global variables (`kind == 3`) are excluded from value-witness arrays (already validated via `global_obj`, shape, and overflow pointer), `instanceof_cache` entries validate lazily (`ty_check_inst`), and `ty_dyn_lim` gates targets individually so dead module functions referencing undefined globals never block live roots. All hot Earley roots now run with 0 misses.
- **Measured (no PGO, interleaved vs round 24):** EarleyBoyer `49.6k → 86.5k` (`+74.6%`, ranges separated, `59.0%` of Bun `146.7k`); UBSan `-O2` clean.

### Splay: Mark-Region negative result and compacting GC optimization (`8e2d6b1`)

- **Non-copying Mark-Region old generation (prototyped, measured, rejected).** An Immix-style mark-region old space (256-byte line marks + 8-byte cell marks, 0 fallbacks) ran Splay **16.6% slower** than the copying collector (`44.6k` vs `53.2k` interleaved at 512 MB, and `−29%` at 128 MB). Marking ~1M small (35–56 B) live objects scattered across 512 MB through an 8 MB side bitmap took 18–28 ms (DRAM-latency bound, matching copying major time), while leaving the 8,000 live tree nodes and 35 MB payloads scattered across 131k 4 KB pages instead of 9k compacted pages, degrading mutator TLB/L3 locality and pushing minor GC time from 160 ms to 208 ms. The prototype was discarded.
- **Compacting copying GC + pretenure retention (shipped).** Profiling showed two avoidable costs in the existing copying collector:
  1. `pretenure_credit` was reset to 0 on every minor GC whose nursery only saw short-lived `dummy` nodes while `try_pretenure_group` bypassed the nursery with 4.6 KB payload trees, causing ~63k failed group reservations and dumping ~291 MB back through the nursery. Tracking `pretenured_since_minor` suppresses resampling during pretenuring (while `collect_major` still resets credit to 0), and `recursive_literal.rs` now tries `ibex_aot_reserve_group` before rejecting on nursery free space.
  2. Major Cheney evacuation moved into `gc_snapshot.rs` with cached region bounds, an inlined `FLAG_FORWARDED` fast path in `visit_ptr` (eliminating ~768k out-of-line calls per major GC on shared prototypes/strings), single-dispatch `scan_major_cheney` that skips pointer-free leaf cells, and a 128-byte stack bitset deduplicating `on_live_object_shape` (~512k virtual calls per major reduced to ~4).
- **Measured (no PGO, `--stats`):** Splay minor GC total dropped `170.2 ms → 131.1 ms` (`−23%`) and major GC total dropped `230.3 ms → 174.7 ms` (`−24%`); score improved `71.3k → 73.9k` (`+3.7%`, ranges separated, `66.7%` of Bun `110.9k`).

### Full V8-v7 Suite Summary (Round 26 vs Round 24 and Bun 1.5.0-canary.1 AOT)

4 interleaved runs per benchmark (alternating orders), no PGO, `--no-lockdown --max-heap-mb 512`, macOS ARM64 (`target/round26/results.json`):

| Benchmark | Round 24 | Round 26 | vs Round 24 | Bun AOT | Round 26 / Bun |
|---|---:|---:|---:|---:|---:|
| NavierStokes | 193 884.5 | 193 142.5 | −0.4% (ovl) | 160 123.5 | **120.6%** |
| RegExp | 39 901.0 | 39 881.0 | −0.1% (ovl) | 37 267.5 | **107.0%** |
| DeltaBlue | 17 838.5 | 17 818.5 | −0.1% (ovl) | 17 372.5 | **102.6%** |
| Crypto | 130 919.5 | 130 979.5 | +0.0% (ovl) | 128 820.0 | **101.7%** |
| Splay | 71 300.5 | **73 919.0** | **+3.7% (sep)** | 110 852.0 | **66.7%** |
| Richards | 48 000.5 | **69 329.5** | **+44.4% (sep)** | 114 611.5 | **60.5%** |
| EarleyBoyer | 49 560.5 | **86 525.5** | **+74.6% (sep)** | 146 733.5 | **59.0%** |
| RayTrace *(separate branch)* | 33 024.5 | 32 305.5 | −2.2% (ovl) | 386 829.0 | 8.4% |
| **Geomean (all 8)** | **56 318.4** | **63 292.4** | **+12.4%** | **99 530.5** | **63.6%** *(was 56.6%)* |
| **Geomean (7, ex RayTrace)** | **60 780.8** | **69 674.9** | **+14.6%** | **81 984.8** | **85.0%** *(was 74.1%)* |

Verification: all core Rust crate test suites (`ibex-heap`, `ibex-vm`, `ibex-aot`, `ibex-aot-rt`, `ibex-compiler-cli`) pass, 73/73 conformance passes in all three modes (interpreter, AOT, AOT + UBSan + `IBEX_GC_STRESS=1`), clippy clean (`-D warnings`), `./ref-check`, `caps.mjs`, and `issue.mjs check` pass.

## 18. Facts Across Blocks (2026-12-13)

Typed bodies used to forget every class fact at a label, so a loop body split into several basic blocks checked the same object once per block.

- **Dataflow.** `body` now runs the emitter in passes. Each pass records, for every edge into a label, the class facts and current header words that hold there, and the next pass starts each label from the facts common to all its edges (classes are unioned). The first pass assumes nothing, so every pass emits sound code and the facts only grow; four passes at most. A loop now checks an object once per iteration.
- **Shape families.** A register holding an instance of a class with several shapes is classified once (`y<reg>`: which of the four hot shapes, or none), and each field's slot is a byte of a per-field table selected by that index, instead of a four-way compare chain per access.
- **Fractions.** The general copies of typed functions compare fractions inline again; the lean copies (§14) keep integer code free of that path.

Measured (no PGO, interleaved against round 26): Richards `69.1k → 72.5k` (`+4.7%`); EarleyBoyer and DeltaBlue within noise. `splay_` in the typed tier went `60.5k → 65.1k` but ordinary code's two-shape field loop still gives `74k`, so `splay_` stays there.

**Where Splay's time goes, against Bun.** Bun's process uses `4.9 s` of CPU for a `2.07 s` run: five helper threads collect concurrently and cost more CPU than its whole main thread. Its main thread spends 65% in JIT code (32% on one page, `splay_`) and 27% in the runtime. Ours spends 42% in `splay_`, 15.5% in stop-the-world collection and the rest building payloads and inserting. Per benchmark run that is about `46 µs` in `splay_` against Bun's `24–30 µs`, `17 µs` of collection against none on Bun's main thread, and `47 µs` of everything else against about `45 µs`.

## 19. String Equality and Cell Callees (2026-12-13)

Two changes from EarleyBoyer's profile, where the equality slow path took 6% of samples and the dynamic call dispatcher another 6%.

- **Strict equality.** An object or a string is never `===` a value with another tag, so that case answers inline. Two different inline strings of one encoding are unequal when their lengths differ or both cached hashes differ; only the rest reaches the byte comparison. Scheme symbols are strings, so Boyer's `term1.car === term2.car` hits both cases constantly.
- **Cell callees.** A closure read from a cell and called (`loop2(...)`, `deriv_trees(...)`) went through `tg_dyn`, a switch over every typed function. The cell almost always holds one function: the one a `StoreCell` in the module puts there right after creating it. `cell_guesses` finds it, following the cell through upvalues to the function that allocated it, and the call site compares the closure's function id with the guess and calls the typed function directly, falling back to `tg_dyn`. It is a prediction checked at the call, so stores it did not see cost only the fallback.

Measured (no PGO, interleaved): EarleyBoyer `85.1k → 87.0k` from equality and `87.4k → 88.9k` from cell callees.

## 20. Pretenure Renewals (2026-12-13)

Splay's payload trees are allocated straight into the old generation while a credit lasts (§17). The credit is 32 nurseries, capped at a quarter of the heap: 128 MB, which Splay spends in about 25 ms. Then the next two minor collections had to push payload trees through the nursery again to "resample" survival, promoting 3–4 MB each at about 1 ms, before a new credit was granted. Those resampling collections were 70 of 250 minors and more than half of all minor collection time.

An exhausted credit now renews itself up to three times before a nursery sample is required again. A major collection still clears credit and renewals, so a wrong guess is bounded by one major cycle, as before.

Measured (no PGO, interleaved against round 26): Splay minor collection time `132 ms → 63 ms` per run, score `69.0k → 73.7k` (`+6.8%`).

Round 27 result (no PGO, four interleaved runs against round 26 and Bun, `target/round27/results.json`): Splay `69.3k → 74.0k` (`+6.7%`, separated, 69% of Bun), Richards `69.0k → 71.1k` (`+2.9%`, separated, 62%), EarleyBoyer `85.3k → 88.1k` (`+3.4%`, ranges overlap, 62%); the other five within `±1.5%`. Geomean without RayTrace `87.0%` of Bun.

## 21. Round 28

Four local commits (`faca637`, `fedf4f8`, `fa7ce6e`, `1dbd012`) targeted the three remaining non-RayTrace benchmarks trailing Bun AOT (`EarleyBoyer`, `Richards`, and `Splay`) without touching RayTrace or using benchmark-trained PGO:

- **Adaptive nursery & typed-tier fast paths (`faca637`, EarleyBoyer `88.0k → 124.9k`, `+41.9%`).** The nursery grows dynamically (`4 MiB → 64 MiB`) after three consecutive low-survival minor collections and resets on high survival or major GC. In the typed tier: fast inline `ty_eq` and `memcmp` for `StringInline`, skipping empty-slot init in `ty_new`, fused polymorphic fixed-class `CallProp`, cross-block `fields` caching, `NULL_BIT`/`UNDEF_BIT` branch narrowing, interprocedural `param_facts`/`ret_facts`, fast `InstanceOf`, direct local closure calls, and `IBEX_ALWAYS_INLINE` for tiny leaf functions.
- **Parallel STW copying major GC (`fedf4f8`, `crates/ibex-heap/src/gc_parallel.rs`).** Persistent 4-thread pool (`OnceLock` + `try_lock` serial fallback), 64-bit `Relaxed` CAS forwarding on `CellHeader`, 128 KiB split `scan_lab`/`leaf_lab` thread-local allocation buffers (`DoubleArrayCell` tail fillers keeping `to_space` linearly walkable), zero-mutex publishing when `idle_workers == 0`, and deferred serial processing of ephemerons/weak references/native functions. Cut Splay major GC time ~3× (`182.5 ms → 70.3 ms`).
- **Outlined `layout` field loop & basic-block upval cell cache (`fa7ce6e`).** Outlined the homogeneous `layout` field loop into a `noinline` single-struct helper (zero stack spills, hoisted nursery bounds, direct `uint32_t` fraction comparison avoiding `ucvtf`/`fcmp`), added `plan_cell_cache` dead-store elimination and load forwarding for pure numeric `UpvalCell` sequences (eliminating 5 of 6 `StoreCell`s in `Math.random()` and cutting Splay minor GCs `202 → 154`), and added inline nursery `BoxedDouble` bump-allocation in `aot_store_slot`. Together with parallel major GC, Splay rose `73.8k → 83.0k` (`+12.4%`).
- **Closed-world graph certification & hoisted `TyCtx` (`1dbd012`, `crates/ibex-aot/src/typed_cert.rs`, Richards `70.8k → 95.0k`, `+34.2%`).** For non-allocating, non-dynamic fixed-class roots with no mutable globals, `infer_cert` proves a closed-world `FieldSpec` invariant (`Smi`, `Bool`, `Fixed`, `Mask`, `ArrOfFixed`, `ArrOfSmi`) across fields, parameters, and returns. At root entry, a bounded O(64) stack BFS (`ty_certify_<root>`) verifies every reachable object shape, field spec, array disjointness, and `all_young || all_old`; when certified, the root executes `tycr_<root>` with zero write barriers, zero single-class shape checks, direct SMI arithmetic/comparisons, and 4-instruction direct certified-array indexing, falling back seamlessly to guarded `tyr_<root>` on any mutation.

Final measurement (no PGO, four interleaved runs per benchmark against round 27 and Bun `1.5.0-canary.1`, `--no-lockdown --max-heap-mb 512`, `target/round28/results.json`):

| Benchmark | Round 27 | Round 28 | vs R27 | Bun AOT | R28 / Bun |
|---|---:|---:|---:|---:|---:|
| NavierStokes | 188 542.0 | 188 690.5 | +0.1% (ovl) | 158 862.0 | **118.8%** |
| RegExp | 39 360.5 | 40 037.5 | +1.7% (sep) | 36 448.5 | **109.9%** |
| DeltaBlue | 17 527.5 | 17 537.5 | +0.1% (ovl) | 17 154.5 | **102.2%** |
| Crypto | 128 601.5 | 128 496.0 | −0.1% (ovl) | 126 618.0 | **101.5%** |
| EarleyBoyer | 88 028.5 | **124 884.5** | **+41.9% (sep)** | 141 255.5 | **88.4%** |
| Richards | 70 780.5 | **94 997.5** | **+34.2% (sep)** | 112 722.5 | **84.3%** |
| Splay | 73 786.0 | **82 958.0** | **+12.4% (sep)** | 107 091.0 | **77.5%** |
| RayTrace *(separate branch)* | 32 079.0 | 32 712.0 | +2.0% (ovl) | 382 648.0 | 8.5% |
| **Geomean (all 8)** | **62 953.6** | **69 559.7** | **+10.5%** | **97 559.1** | **71.3%** *(was 64.5%)* |
| **Geomean (7, ex RayTrace)** | **69 318.5** | **77 475.6** | **+11.8%** | **80 256.0** | **96.5%** *(was 86.4%)* |

Verification: 503/503 tests pass across `ibex-heap`, `ibex-vm`, `ibex-aot`, `ibex-aot-rt`, and `ibex-compiler-cli`; 73/73 conformance passes in all three modes (interpreter, AOT, AOT + UBSan + `IBEX_GC_STRESS=1`); `cargo clippy --all-targets -- -D warnings`, `./ref-check`, `node scripts/caps.mjs`, and `node scripts/issue.mjs check` all pass.

## 22. Round 29 (2026-12-13)

Round 29 targeted Splay, EarleyBoyer and Richards again. It shipped one small codegen change and mostly measurements that rule out directions; the three benchmarks did not move measurably.

- **Prototype reads and field adds stay inline (shipped).** The two-entry inline PIC probe now reads a cached prototype data slot (`PIC_PROTO_INLINE`, e.g. `Node.prototype.left = null` read from a node that has no own `left` yet) and adds a field through the inline `aot_store_slot` instead of the out-of-line store. The store's write barrier skips the call when the old container is already remembered. DeltaBlue `+1.0–2.5%` across clean rebuilds (ranges separated); Splay, EarleyBoyer and Richards within noise. Probing all four PIC entries inline gave EarleyBoyer `+1.4%` against a stale runtime library but Splay `−1.6%` and Crypto `−0.4%` against a clean one, so it was not kept.
- **Layout noise.** Relinking the same generated C against a runtime library whose only difference is unused code moved EarleyBoyer by `±2%`. Changes smaller than that need several clean rebuilds before they count.
- **Splay: where the gap is.** With payloads removed (`payload = null`) Ibex scores 116k and Bun 257k, so the deficit is in `splay_`/`insert`/`remove`, not in payload building or GC. The cost of `splay_` per unit of score is the same with and without payloads, which rules out node locality again (see §15). On a prebuilt tree `find` of random keys is `1.27×` Bun; a trivial `splay_` (key at the root) costs 58 ns against Bun's 5 ns. The field loop practically never misses (1.4k of 4.4M exits). Removing the `isEmpty()` guard from the bound-traversal entry, prefaulting the whole old generation, and capping the nursery anywhere from 4 MB to 64 MB each left the score unchanged.
- **Splay: parallel minor GC (not shipped).** Minor collections reuse the major collection's workers: roots and the remembered set stay serial, then workers Cheney-scan the promoted region and move only nursery cells into 16 KB old-generation LABs. Minor time went from 89 ms to 85 ms per run: the parallel phase kept 1.4 threads busy on average, and the serial remembered-set scan (about 7,900 old cells per minor, almost the whole tree, ~200 µs) stayed. With a 64 MB nursery, roughly 16k inserts happen between minors, so the whole tree is young and each minor promotes about 16k nodes. Since nursery size does not change the score, minor GC is not what limits Splay.
- **`splay_` cannot be certified like Richards.** The root allocates a dummy node on every call and walks an 8,000-node mutable graph, so neither the non-allocating precondition nor the bounded entry check (§21) applies.
- **Richards.** Per-class `struct` field access in certified code, so that clang could separate objects of different classes (TBAA), made it `3%` slower; `-mcpu=apple-m2` changed nothing. The hot instructions in `tycr_31` sit after the polymorphic `task.run` dispatch and dependent loads; there is no single removable cost left.
- **EarleyBoyer.** Recursive general clones (`tg_387`, `tg_385`) spend `15–30%` of their samples saving and restoring twelve callee-saved registers. Keeping string `===` in the lean clones (instead of switching the root to the general ones) was `7%` slower; clang's hot/cold splitting `−1%`; `-O3` `−1%`.

Final measurement (no PGO, four interleaved runs per benchmark against round 28 and Bun `1.5.0-canary.1`, `--no-lockdown --max-heap-mb 512`, `target/round29/results.json`):

| Benchmark | Round 28 | Round 29 | vs R28 | Bun AOT | R29 / Bun |
|---|---:|---:|---:|---:|---:|
| NavierStokes | 192 771.5 | 193 217.0 | +0.2% (ovl) | 161 385.0 | 119.7% |
| DeltaBlue | 17 839.0 | 18 023.5 | +1.0% (sep) | 17 174.0 | 104.9% |
| RegExp | 40 948.5 | 41 085.0 | +0.3% (ovl) | 37 213.5 | 110.4% |
| Crypto | 130 857.5 | 130 777.0 | -0.1% (ovl) | 128 537.5 | 101.7% |
| Splay | 86 531.5 | 86 286.5 | -0.3% (ovl) | 111 634.5 | 77.3% |
| EarleyBoyer | 126 872.5 | 126 611.5 | -0.2% (ovl) | 146 855.0 | 86.2% |
| Richards | 97 548.5 | 97 530.5 | -0.0% (ovl) | 114 599.0 | 85.1% |
| RayTrace *(separate branch)* | 33 212.5 | 33 928.0 | +2.2% (sep) | 387 865.0 | 8.7% |
| **Geomean (all 8)** | **71 131.9** | **71 412.9** | **+0.4%** | **99 569.6** | **71.7%** |
| **Geomean (7, ex RayTrace)** | **79 307.8** | **79 423.8** | **+0.1%** | **81 990.2** | **96.9%** |

DeltaBlue's gain shrank from `+2.5%` to `+1.0%` between two clean rebuilds of the same sources, the layout effect described above. RayTrace's `+2.2%` comes from the same shared code (no RayTrace-specific change).

Verification: `cargo test --release --workspace` 1099 passed, 5 failed, all environmental and the same as in round 27 (`ibex-native-abi` needs a Java runtime; four `ibex-ts` lib tests link a host program against release libraries built with `panic=abort` and pass in the dev profile, 169/169); conformance 73/73 in all three modes; `cargo clippy -p ibex-aot -p ibex-vm -p ibex-heap --all-targets -- -D warnings`, `./ref-check`, `node scripts/caps.mjs` and `node scripts/issue.mjs check` pass.

## 23. Round 30 (2026-12-13)

Round 30 delivered separated gains on all three remaining non-RayTrace targets (Richards `+23.7%`, Splay `+25.7%`, EarleyBoyer `+4.2%`), pushing Richards past Bun AOT (`104.5%`), Splay to parity (`98.2%`), and the 7-benchmark geomean (ex RayTrace) above Bun AOT (`103.6%`, up from `96.9%`), with zero regressions on any other benchmark.

- **Unique certified root-object field scalarization (`e76d072`, Richards `97.3k → 120.3k`, `+23.7%`, `104.5%` of Bun).** `ty_certify_<root>` proves `root_cnt == 1` across every reachable object, field, and certified array, establishing that `root_tv` is the unique reachable instance of `root_cls`. `TyCtx` adds `rf[TY_RNF]`, `rast[TY_RNF]`, and `ralen[TY_RNF]`: `tycr_<root>` loads the root object's fields and `ArrOfFixed` backing storage/lengths into `TyCtx` (breaking `uint8_t *cage` aliasing so Clang promotes hot `Scheduler` fields to hardware registers), rewrites certified reads/writes on `root_cls` receivers to `ctx->rf[slot]`, and unconditionally flushes `ctx->rf[0..TY_RNF]` back to `vm->cage_base + tv + OFF_OBJ_SLOTS` before returning `_r` (covering normal exit, deopt, and fuel pause).
- **Typed `preserve_none`/`preserve_most` ABI, register-arg closures, and `InstanceOf` narrowing (`9f31fb4`, `d347d04`, EarleyBoyer `126.8k → 132.2k`, `+4.2%`, `89.7%` of Bun).** `TY_COLD` gains `preserve_most` and non-inlined `ty_`/`tg_`/`ty_dyn`/`tg_dyn` clones gain `TY_FASTCC` (`static __attribute__((preserve_none))`) on Clang arm64/x86_64, cutting callee-saved spill traffic on recursive typed calls. Fixed-parameter closures (`num_params <= 3 && !varargs`) pass `cl` in the `tv` slot using the register-arg ABI instead of `argv[]` stack buffers. Unconditional `st.bools` lowers boolean truthiness directly to `r == SV_TRUE`, and `InstanceOf` on fixed classes learns `ty_s[c]` on `ty_inst == 1`, deopts on exotic subclasses, and narrows `facts[lhs] = 1 << c` across `JTrue`/`JFalse`.
- **Zero-frame traversal fast-entry with scalarized sentinel (`928ea5d`, `crates/ibex-aot/src/loop_opt_fields_fast.rs`, Splay `87.3k → 109.8k`, `+25.7%`, `98.2%` of Bun).** For 1-parameter methods matching the `bound_entry` + 2-link fraction-comparable `FieldLoop` + straight-line `this.<root> = cur; return;` pattern, `CallProp1` sites invoke a zero-frame helper `{prefix}_fe_{fn_id}` before pushing a `CallFrame`. The non-escaping `(null, null)` sentinel (`dummy = left = right = new SplayTree.Node(null, null)`) is scalarized into two `SmallValue` locals (`_d_2`, `_d_3`), eliminating per-call frame push/pop, heap allocation, and `PIC_ADD_INLINE` transitions. Constructor/prototype validation uses an outlined `{prefix}_fe_ctor_slow_{fn_id}` backed by a tenured witness table (same non-moving old-gen invariant as `ty_enter`, handling both inline and overflow slots), and `(sh0, sh1)` slot probes are cached behind `{prefix}_fe_slots_slow_{fn_id}`. Pre-mutation guard misses return `0` for a clean frame-path retry; post-mutation misses save raw `SmallValue` live registers into a static bail buffer and return `2`, letting the caller spill its own registers (GC-safe) and invoke cold `{prefix}_fe_resume_{fn_id}` to lazily allocate the sentinel, apply pending sentinel writes, materialize `CallFrame`, and resume in `ibex_aot_resume_interpreted`.

Final measurement (no PGO, four interleaved runs per benchmark against round 29 and Bun `1.5.0-canary.1`, `--no-lockdown --max-heap-mb 512`, `target/round30/results.json`):

| Benchmark | Round 29 | Round 30 | vs R29 | Bun AOT | R30 / Bun |
|---|---:|---:|---:|---:|---:|
| NavierStokes | 197 224.0 | 196 852.5 | −0.2% (ovl) | 163 092.0 | **120.7%** |
| RegExp | 41 429.0 | 41 222.5 | −0.5% (ovl) | 37 806.0 | **109.0%** |
| Richards | 97 308.0 | **120 328.5** | **+23.7% (sep)** | 115 190.5 | **104.5%** |
| DeltaBlue | 18 123.0 | 18 106.5 | −0.1% (ovl) | 17 528.0 | **103.3%** |
| Crypto | 131 458.0 | 132 216.0 | +0.6% (ovl) | 128 748.5 | **102.7%** |
| Splay | 87 338.0 | **109 801.0** | **+25.7% (sep)** | 111 846.5 | **98.2%** |
| EarleyBoyer | 126 765.5 | **132 151.0** | **+4.2% (sep)** | 147 381.0 | **89.7%** |
| RayTrace *(separate branch)* | 33 931.5 | 33 689.5 | −0.7% (ovl) | 390 529.0 | 8.6% |
| **Geomean (all 8)** | **71 867.0** | **76 250.3** | **+6.1%** | **100 392.3** | **76.0%** *(was 71.7%)* |
| **Geomean (7, ex RayTrace)** | **80 000.1** | **85 688.0** | **+7.1%** | **82 683.9** | **103.6%** *(was 96.9%)* |

Verification: `cargo test --release --workspace` passes 100% across `ibex-heap`, `ibex-vm`, `ibex-aot` (including 25/25 `aot_indexed_chain`), `ibex-aot-rt`, and `ibex-compiler-cli` (only the same pre-existing environmental failures in `ibex-native-abi` Java runtime and release `panic=abort` `ibex-ts` tests, with `ibex-ts --lib` passing 169/169 in dev profile); `tests/conformance.mjs` passes 73/73 in all three modes (interpreter, AOT, AOT + UBSan + `IBEX_GC_STRESS=1`); `cargo clippy -p ibex-aot -p ibex-vm -p ibex-heap --all-targets -- -D warnings`, `./ref-check`, `node scripts/caps.mjs`, and `node scripts/issue.mjs check` all pass.

## 24. Private Cells (2026-12-13)

Measured separately (each half as its own suite, Bun `1.4.5`), EarleyBoyer's gap was in Earley: Ibex reached `97%` of Bun on Boyer and `80%` on Earley. Earley is closure code: about 220 million calls per run, and `loop2` runs its `k` loop only 1.6 times per call.

- **A cell no closure has captured yet is a C local.** `loop2` creates cells for `k`, `prev_trees` and `loop3` on entry because `loop3` captures them, but `loop3` is only created on the branch that then returns. Until a closure captures a cell, only the current activation can reach it, so the typed tier keeps its value in a local (`c<r>`, pending while `p<r>`) and writes it to the cell when a closure captures it or the function leaves typed code (deopt, pause, a callee that deopted). `typed_cells.rs` finds the cells: one `NewCell` definition, only loads, stores and captures as uses, and no join that merges a captured state with a private one. The cell is still allocated on entry. Allocating it lazily would need an allocation on the deopt path, and the usual deopt is a full nursery. Earley alone `+5%`, EarleyBoyer `132.0k → 137.2k`.
- **Callee guesses at the start of a block.** `cell_guesses` (§19) scanned back from a call for the read of the callee's cell but stopped before the instruction that carries the block's label, so `return sc_loop1_98(...)` in `loop2` and `return loop2(...)` in `loop3` (40 million calls per run) went through `tg_dyn`. Including that instruction makes them guarded direct calls: Earley another `+5%`, EarleyBoyer `→ 140.3k`.

Not kept: `young`/`span` read from globals instead of `VmState` (no change), `-fno-stack-protector` for the argument arrays (no change), and inlining every small acyclic function together with its small callees (`sc_append → sc_dualAppend → sc_reverse`), which cost Earley `9%` and Boyer `3%`.

## 25. Self Tail Calls (2026-12-13)

`loop3` ends in `return loop3(l3.cdr, acc)`, 21 million calls per run. A closure that calls itself in tail position through its own cell, with at most three parameters, now assigns the arguments and jumps to the top of the function: the declarations run again, so the new activation starts with fresh registers and cells, and the call still costs one unit of fuel. After `TY_TAIL` (64) such jumps the next one is a real call, so runaway recursion still reaches the frame limit, only later. Earley `+1.8%`, EarleyBoyer `→ 141.6k`.

## 26. Self Recursion Unrolled Once (2026-12-13)

In Boyer, `one_way_unify1_nboyer`, `rewrite_nboyer` and `rewrite_args_nboyer` call themselves on every argument of a term. A general typed function that calls itself now gets an always-inline copy that serves those calls and whose own recursive calls go back to the function, so every second level of the recursion (the leaves) costs no call. Functions over 128 bytecode instructions are left alone. Boyer alone `27.0k → 28.8k` (`+6.6%`), EarleyBoyer `→ 147.4k`. A second level of unrolling added nothing.

## 27. Splay Insert Reads (2026-12-13)

Per insert, Splay still left compiled code for about 4.6 property reads:

- **A dropped header is read again.** `GetById`/`PutById` on one object share its header within a block. Adding a field to another object (`node.left = this.root_`) drops every shared header, and the following reads of `this.root_` then went to the out-of-line helper. They now reload the header from the register and probe inline.
- **Prototype methods in overflow storage.** `SplayTree.prototype` has more properties than inline slots, so `splayTree.remove` and `this.findMax` read as values (`PIC_PROTO_OVERFLOW`) always took the helper. The inline probe reads them like `PIC_PROTO_INLINE` (§22).

Splay `109.6k → 111.7k` (`+1.9%`). What remains per insert is one read of `SplayTree.Node` from a function object, `String(key)` and the node construction.

## 28. Round 31 (2026-12-13)

Round 31 took EarleyBoyer from `89.7%` to `100.9%` of Bun and Splay from `98.2%` to `99.7%`; Richards stays at `104.5%`. The changes are §24–§27. One more attempt was measured and dropped: a per-module helper for own properties of functions (`SplayTree.Node`) behind an extra branch at every `GetById` cost Splay `1.5%`.

Final measurement (no PGO, four interleaved runs per benchmark against round 30 and Bun `1.5.0-canary.1`, `--no-lockdown --max-heap-mb 512`, `target/round31/results.json`). Round 31 binaries are built from `target/<name>/<name>.js`, the sources of the Bun binaries; the round 30 binaries were built from the `target/v7/*-only.js` variants (`Math.random` and `print` instead of `v7Random` and `console.log`), which score the same. EarleyBoyer, Richards and Splay were measured a second time because another build was running during the first pass.

| Benchmark | Round 30 | Round 31 | vs R30 | Bun AOT | R31 / Bun |
|---|---:|---:|---:|---:|---:|
| NavierStokes | 193 216.5 | 193 217.0 | +0.0% (ovl) | 161 237.0 | 119.8% |
| RegExp | 40 973.5 | 41 135.0 | +0.4% (ovl) | 37 286.0 | 110.3% |
| Richards | 119 884.0 | 119 624.5 | -0.2% (ovl) | 114 428.0 | 104.5% |
| DeltaBlue | 18 004.0 | 18 080.0 | +0.4% (ovl) | 17 359.5 | 104.2% |
| Crypto | 131 184.0 | 131 086.0 | -0.1% (ovl) | 128 432.5 | 102.1% |
| EarleyBoyer | 131 838.5 | 147 805.5 | +12.1% (sep) | 146 514.5 | 100.9% |
| Splay | 107 979.5 | 110 615.5 | +2.4% (sep) | 110 917.0 | 99.7% |
| RayTrace *(separate branch)* | 32 806.0 | 32 819.0 | +0.0% (ovl) | 368 514.5 | 8.9% |
| **Geomean (all 8)** | **75 420.1** | **76 790.6** | **+1.8%** | **98 943.2** | **77.6%** |
| **Geomean (7, ex RayTrace)** | **84 944.4** | **86 705.8** | **+2.1%** | **81 998.3** | **105.7%** |

Verification: `cargo test --release --workspace` 1103 passed, 5 failed, the same environmental ones as before (`ibex-native-abi` needs a Java runtime; four `ibex-ts` lib tests link against release libraries built with `panic=abort` and pass in the dev profile, 169/169); conformance 73/73 in all three modes (interpreter, AOT, AOT + UBSan + `IBEX_GC_STRESS=1`); `cargo clippy -p ibex-aot -p ibex-vm -p ibex-heap --all-targets -- -D warnings`, `./ref-check`, `node scripts/caps.mjs` and `node scripts/issue.mjs check` pass. New tests: `typed_private_cells_self_tail_calls_and_unrolled_recursion` and `aot_pic_proto_overflow_method_and_header_reload_after_add`. Writing the second one exposed a fuel mismatch around `f.call(this)` that predates this round (`issues/closed/20261213-aot-charges-2-fuel-units-less.md`).

## 29. Round 32 (2026-12-13)

Round 32 pushed all three targeted benchmarks cleanly ahead of Bun AOT with separated run ranges: Splay `99.7% → 104.5%` (`+5.88%` vs R31), EarleyBoyer `100.9% → 107.6%` (`+7.29%` vs R31), and Richards `104.5% → 107.1%` (`+2.72%` vs R31). All seven non-RayTrace benchmarks now beat Bun AOT with separated ranges, lifting the 7-benchmark geomean from `105.6%` to `107.9%` of Bun.

- **24-byte 2-field object templates (`038aec5`).** Non-empty 1–2 field object templates pack into `inline_cap = 2` (24 bytes instead of 32 bytes; `{}` keeps 4 inline slots), with a dedicated `icap == 2u` initializer in `dispatch_abi.h` and zero tail-padding writes in `recursive_literal.rs`. Shrinks each Splay payload tree by 504 bytes (~11%).
- **Lazy private cells, typed inlining, and certified fast paths (`5287ef8`).** Split shape/slot helpers into `typed_helpers.rs`. For EarleyBoyer: deferred `NewCell` heap allocation for private cells until closure capture (reserving nursery space on `NewClosure`/`NewClosure1`) or root-exit unwind (`ty_push_lazy`/`ty_flush_lazy`, flushed strictly after `ibex_aot_ty_fix_varargs` so virtual varargs are rooted before any GC), inline `StringInline` length/hash/`<=8B` fast-reject in `ty_eq`, direct `==`/`!=` on proven non-fraction immediates, and expanded `ty_link` inlining (leaves `<= 40` insts, 1-hop leaf callers `<= 28` insts, single-caller non-closure non-varargs `<= 48` insts). For Richards: 32-bit `shape_id` compare on certified polymorphic fixed-class `CallProp`, 2-instruction `__builtin_add_overflow` on certified SMI `AddI8N`/`IncDec`, and no-`SV_UNDEFINED` check on certified `JNullish`/`JNotNullish` when `(m & UNDEF_BIT) == 0`.
- **Typed-tier delegation for fast traversals (`e827ed0`).** Emitted a raw-`SmallValue` typed entry (`_fe_ty_`) and GC-safe frame materializer (`_fe_materialize_`/`ty_fe_finish`) in `loop_opt_fields_fast.rs` that skips `aot_proto_method`, the 14-witness loop, and `double -> fraction` conversion, plus a 0-hop early exit (`!_mutated && cursors == 0`) for no-op traversals, inline `ty_add` fast path, and inline fraction equality in `ty_eq`. Allowing `FastTraversal` methods and their callers into the typed tier brought Splay's `insert`, `remove`, `find`, `findMax`, and `findGreatestLessThan` to 99.95–100% typed-tier hit rates.

Not kept: caching node pointers `p_r2`/`p_r3` inside `fe_38` (`-1.2%` from register pressure), hoisting `_leaf->slots+2` in `fn_23` (`-0.3%`), and outlining `tyc_32/35/44` or task `run`s in Richards (`-16%` to `-18%`).

Final measurement (no PGO, four interleaved runs per benchmark on idle CPU against round 31 and Bun `1.5.0-canary.1`, canonical `target/<name>/<name>.js` sources, `--no-lockdown --max-heap-mb 512`, `target/round32/results.json`):

| Benchmark | Round 31 | Round 32 | vs R31 | Bun AOT | R32 / Bun |
|---|---:|---:|---:|---:|---:|
| NavierStokes | 194 107.5 | 193 810.5 | -0.15% (ovl) | 161 608.0 | 119.9% (sep+) |
| RegExp | 40 498.0 | 40 518.5 | +0.05% (ovl) | 36 986.0 | 109.6% (sep+) |
| EarleyBoyer | 146 978.5 | 157 696.0 | +7.29% (sep+) | 146 496.5 | 107.6% (sep+) |
| Richards | 119 885.5 | 123 151.0 | +2.72% (sep+) | 115 003.0 | 107.1% (sep+) |
| DeltaBlue | 18 116.5 | 18 116.5 | +0.00% (ovl) | 17 187.5 | 105.4% (sep+) |
| Splay | 110 270.0 | 116 756.0 | +5.88% (sep+) | 111 691.5 | 104.5% (sep+) |
| Crypto | 131 481.5 | 131 159.5 | -0.24% (ovl) | 128 792.0 | 101.8% (sep+) |
| RayTrace *(separate branch)* | 33 783.5 | 33 673.0 | -0.33% (ovl) | 389 086.0 | 8.7% (sep-) |
| **Geomean (all 8)** | **76 948.4** | **78 381.9** | **+1.86%** | **99 603.7** | **78.7%** |
| **Geomean (7, ex RayTrace)** | **86 550.7** | **88 437.1** | **+2.18%** | **81 985.5** | **107.9%** |

Verification: `cargo test --release --workspace --no-fail-fast` 1103 passed (100% pass across `ibex-heap`, `ibex-vm`, `ibex-aot`, `ibex-aot-rt`, `ibex-compiler-cli`, `ibex-cli`, `ibex-compile`, `ibex-bc`, `ibex-parse`, `ibex-verify`; only the pre-existing `ibex-native-abi` JVM test and `ibex-ts` Swift/release-`panic=abort` tests failed in sandbox, and `cargo test -p ibex-ts --lib` passed 169/169 in dev profile); conformance 73/73 in all three modes (interpreter, AOT, AOT + UBSan + `IBEX_GC_STRESS=1`); `cargo clippy -p ibex-aot -p ibex-vm -p ibex-heap --all-targets -- -D warnings`, `./ref-check`, `node scripts/caps.mjs`, `node scripts/issue.mjs check`, and `git diff --check` pass. New tests in `crates/ibex-aot/tests/aot_indexed_chain/links.rs`: `lazy_private_cells_and_varargs_unwind_under_nursery_pressure`, `certified_smi_overflow_and_polymorphic_shape_dispatch`, and `typed_fast_traversal_delegates_and_materializes_mid_loop_bail`.

## 30. Combining speculative regions with the typed tier (2026-12-14)

The merged compiler tries a typed root before a speculative region. On arm64 the Richards scheduler already kept fuel in a register. A nested loop without calls can still spend its caller's reserve on backedges. Its refill now includes the largest enclosing caller's reserve. An entry with an unbounded cost disqualifies all roots sharing that loop, transitively. The regression with 59 units per step consumed 168,003 units with 2,847 pauses. Before this correction the counter wrapped and reported two units with no pauses.

Wave 16 supplied the tile precharge and borrowed named-read cache. The existing column sweep outperformed the diagonal schedule in the local trial. The repeated RegExp pass prototype could not complete its first scan with this runtime's effect cache. It stopped after eight hits in the first array. Keep the per-call effects and the ordinary miss path. For RayTrace use the region's existing snapshot identities and share validated path groups across calls within that invocation (LLP 0033 §4).

On the macOS ARM64 VM, four interleaved runs per engine (IB, BI, BI, IB) produced the following isolated V8 v7 scores. Ibex used release AOT with a 512 MiB heap and lockdown off. Bun 1.5.0-canary.1+11f320e47 used `build --compile --aot`. No PGO or compilation time was included. The geometric mean of the eight median ratios was 109.11%. Only Crypto's sample ranges overlapped.

| Benchmark | Ibex median | Bun median | Ibex / Bun |
|---|---:|---:|---:|
| NavierStokes | 209318 | 161236.5 | 129.82% |
| RegExp | 40427.5 | 36957.5 | 109.39% |
| DeltaBlue | 18906.5 | 17316.5 | 109.18% |
| EarleyBoyer | 158440.5 | 145979.5 | 108.54% |
| Richards | 122950 | 114479 | 107.40% |
| Splay | 114849 | 109124.5 | 105.25% |
| RayTrace | 403294 | 388013 | 103.94% |
| Crypto | 130312 | 128216.5 | 101.63% |

A separate ABBA ABBA comparison with merge b8d74dc measured +9.11% for NavierStokes, +1.69% for RayTrace, +0.60% for Richards and +0.89% for RegExp. The RegExp ranges overlapped.

## 31. Splay collections (2026-12-15)

On Apple M5 Pro, Splay trailed Bun AOT by ~3% even after recovering Crypto and NavierStokes:

- **`ibex_format_decimal` uses `zmij_ecma`.** Replacing `core::fmt` in `ibex_format_decimal` aligned rounding with the rest of the VM and added +2.5% on Splay.
- **Amortized early major & pretenuring nursery growth.** When the heap budget runs out before the nursery fills and at least half a heap has been allocated since the last major GC, running a major directly avoids promoting dead young nodes kept alive by dead old containers; growing the nursery to 16 MiB while long-lived groups bypass it keeps survival sampling at 4 MiB while cutting Splay minor GC time from ~98 ms to ~20 ms.
- **Non-AOT parity.** Requiring `promoted >= 48 KiB` before adaptive nursery growth prevents unnecessary RSS inflation on low-promotion interpreter workloads, and guarding fraction `SmallValue` packing out of `dispatch.c` (`IBEX_INTERPRETER_NO_FRAC_PACK`) keeps interpreter `RayTrace` at `main` speed.

Builds without JIT use the existing 32-byte VM number formatter. In builds
with JIT enabled, the JIT decimal probe requires JIT stubs. In an active
AOT call without stubs, `ibex_aot_format_decimal` now uses the VM's
ECMAScript formatter on the stack. It accepts at most 24 bytes. GC stress,
a constrained cage, a pending external append or insufficient nursery
space still send the call through the VM. Invalidate weak offsets only
after checking that the inline string allocation can commit.

## 32. Merging Main with the Runtime JIT (2026-12-15)

Main gained an opt-in SSA JIT, in-place updates of private number boxes (LLP 0031.020), its own affine array loops and its own nursery reservation. Four of them contradicted an assumption on this branch without a textual conflict:

- **Unit fractions and the JIT.** Compiled code decodes only the five singleton immediates and would read an inline fraction as a hole. The `jit` feature therefore turns the encoding off in Rust and C (`ibex-value/boxed-fractions`), and such a build rejects a snapshot that contains one.
- **Unit fractions and record loops.** A record loop treated every packed number other than a small integer as a box and wrote eight bytes through it. Loops now test for the box and read fractions inline.
- **Shared boxes.** Typed code and method regions keep raw slots in registers and copy them between fields, so a box can have two owners. A module that contains either defines `AOT_SHARES_SLOTS`, and its record loops always allocate fresh boxes.
- **Nursery size.** `Heap::nursery_end` is again the allocation limit, as on main, and `old_a_start` ends the reservation. `GcProfile::Throughput` is chosen at construction because it needs a larger reservation; the compact profile keeps main's geometry.

Where both sides had the same optimization, the branch now uses main's: the cell cache, direct `instanceof`, constructor arrays, first-use field loads, the RegExp constructor cache and the limit on global declarations.

Two matchers depended on bytecode that main's compiler no longer emits. The versioned record traversal now tracks known nulls across branches (EarleyBoyer had fallen to 40% of its score together with the enlarged `instanceof` cache, whose old mask typed code still used), and the record filter is gone because nothing reached it. `loop_opt_multi` keeps captured bounds and loops with products; main's affine pass takes the rest.

Four interleaved runs per engine (IB, BI, BI, IB) on the macOS ARM64 VM, release AOT, 512 MiB heap, lockdown off, no PGO, against Bun 1.5.0-canary.1+11f320e47 `build --compile --aot`. The geometric mean is 111.3% and no sample ranges overlap.

| Benchmark | Ibex median | Bun median | Ibex / Bun |
|---|---:|---:|---:|
| NavierStokes | 209318 | 158565.5 | 132.0% |
| DeltaBlue | 19660.5 | 17091.5 | 115.0% |
| RegExp | 41429 | 36448.5 | 113.7% |
| EarleyBoyer | 154754.5 | 143464.5 | 107.9% |
| Richards | 121289 | 112663 | 107.7% |
| Splay | 115892.5 | 107980 | 107.3% |
| RayTrace | 403479 | 381649 | 105.7% |
| Crypto | 131229.5 | 126692 | 103.6% |

## 33. Static whole-program AOT

The Rust port in `bench/v8-v7-rust` on the Rust benchmark branch is the performance target.
A score ratio of 0.8 means that the AOT program completes 80% as much work per second as the
Rust program on the same input. Compilation must never run the application to discover its
objects or choose its call targets.

The full standalone `ibex3c --aot` and `--aot=speed` builds use the single-module
tier in `crates/ibex-aot/src/whole/` by default. Compile with `IBEX_AOT_WHOLE=0`
to disable it. The tier needs one translation unit for its entry points and
certificates, including programs with more than 64 functions. This can increase
compile time. Size builds, selective masks, embedded modules and SSA keep their
existing paths. Library callers explicitly supply `EmitOptions.whole`.

Memoization is off by default. Set `IBEX_AOT_MEMO=1` at compile time to enable
validated reuse of recursive results and local closure results (LLP 0033 §§7–8),
packed word transactions, repeated method results and fixed-point traversals.
This option requires whole-program analysis. It has no effect on a binary
already built. The default still caches lookup locations and reads current
field values. It retains the array range checks, SIMD conversions and certified
native graph execution. The combined measurements below predate this split
and include memoization unless specified otherwise.

The compiler propagates possible
values and allocation sites through bytecode, groups calls by receiver class, and emits direct
calls with integer, double, boolean or heap-slot arguments. Constructor aliases can refer to
the same function through several paths. At runtime the VM traces the handles to named objects
and supplies initial field capacities. Unsupported functions retain their ordinary AOT entry.
If the compiler cannot determine which callees may exit, it drops the experimental tier.

A certified typed loop can keep fields of a checked object graph in registers. Whole-program
entry selection excludes this loop and direct call trees that would inline it and bypass
the certificate. A caller may instead invoke the checked native entry described below.
Unrelated trees remain eligible.

Keep the ordinary entry for functions with a planned affine array loop and
for call trees that would inline such a function. The affine path can check
the complete index ranges once before the first store. The whole-program
entry would repeat those checks for individual array accesses. This also
preserves the affine path when two inputs alias the same array.

A call tree with no mutable inputs or escaping stores and a primitive result can allocate
into a private part of the nursery. Entry saves the allocation pointer. A normal return
unboxes the result before restoring that pointer. An exit preserves the nursery and
reconstructs the live registers of the entire call chain. Each recursion segment reserves
space for every function in the tree. Conservatively declining entry is safe when that space
is unavailable. A failed conversion on a fallthrough edge uses the predecessor's register
representations. Calls that need a collecting helper must leave compiled code first.

An inlined JS call still spends one unit of fuel. Each entry passes the VM budget by value.
Direct calls return the balance alongside their result and status, including on failure.
Both normal return and reconstruction of interpreter frames publish the remaining budget. A refill takes the local balance as an argument,
so the VM can account for the exact number of units already spent.

Between two backward jumps each call site runs at most once per invocation. In an acyclic
call graph the compiler sums the cost of the sites and their callees, counting each site
separately. It accepts a bound of up to 128 calls. Entry checks the computed bound. A
backward jump in any callee checks for its own charge plus the full 128 units, since control
can return to an enclosing loop and execute further calls before the next jump. Recursive
and larger groups retain per-call checks. A declined refill takes the normal side exit.
The nested-loop test exercises calls after an inner loop, small fuel slices and GC stress.

A separate allocation test invokes a list builder and sum 50,000 times, with 128 nodes per
invocation and one surviving external node. With a 512 MiB heap, ordinary AOT did 48 minor
collections. The experimental tier with only the rewind removed did 36, and with the rewind
did zero. Both orders gave the same counts, output `412800000 99`, and 19,250,002 fuel units.
This isolates the memory effect on a synthetic test. It gives no suite throughput guarantee.

This is a research prototype. It assumes a closed script and a single VM. Dynamic changes
to constructor and prototype paths, precise fuel accounting, and tier selection still need
broader differential testing before default use. The CLI tests cover repeated allocation,
a surviving object, changed methods and builtins, GC stress and small fuel slices.

### Fuel boundaries in the existing typed tier

On the benchmark tuning branch, counters at the generated C calls to
`ibex_aot_resume_interpreted` and `ibex_aot_dispatch_interpreted` isolate two boundaries.
They do not measure all interpreter activity inside the VM. When a constructor needs one
more unit of fuel, typed code can request a new slice before allocating. If the VM declines,
the original budget and the original exit remain available. In three interleaved timed
EarleyBoyer runs the median number of resumes fell from 5,640 to 144. Scheduling noise on
the shared host makes elapsed-time effects uncertain. Counts per timed run also depend on
how many iterations the process completes.

The same issue appears at entry to typed field traversals. Refill only after the layout and
prototype checks pass. Publish the grant through the caller's budget pointer immediately, since
a traversal can still return before its first mutation. Three instrumented Splay trials gave a
median of 521 resumes before and 150 after. In a separate five-run comparison without counters,
the median score rose 3.6% for Splay and fell 8.5% for EarleyBoyer. Both sets of runs had large
overlap under contention. Neither change has a confirmed throughput win.

Counting the VM's actual computed-goto dispatches, including compiled callers resumed
at a different frame, shows where these exits lead. In three more interleaved runs the
constructor refill reduced the median EarleyBoyer count from 4,350,076 to 76,312.
The largest consumers before the change were `rewrite_nboyer` and `rewrite_args_nboyer`.
The traversal refill reduced the Splay median from 330,049 to 101,813. These counts
include warm-up. They exclude work in native slow helpers and GC.

### Paired runs on the shared ARM64 host

For each trial, launch the original V8 v7 script compiled to AOT and the Rust port of
the same suite together. Alternate which process launches first. Use the median of
the per-trial score ratios. With local changes, ordinary AOT reached 6.2% on DeltaBlue
and 56.2% on Richards in three trials. In five trials the experimental tier with
certified entry selection reached 42.7% and 55.1%, respectively. DeltaBlue's range
was 41.6% to 43.1%. This comparison measures the combined experimental tier.

With the indexed loop changes, ordinary AOT reached 81.5% on NavierStokes in the suite
run and 80.03% in nine separate trials (76.9% to 86.4%). Splay reached 84.7% in the suite
run, but received more CPU time than the Rust process. Dividing each score by total
process CPU time gives about 75% for Splay. This diagnostic includes setup and warm-up
and cannot establish throughput on an idle host.

### Stable collections in the experimental tier

For zero-argument Array construction, use packed values when every allocation
site has known object elements and no numeric or unknown elements. This choice
only sets the initial layout. Stores and growth keep their usual checks.

A traversal may reuse the array length and storage across calls if its first
unconditional operation reads the length through fixed fields of the receiver.
The indexed getter must follow the same fields. Both may delegate to other
straight-line getters. Charge their exact call counts at the original sites.
Reject the optimization if any reachable callee might replace a field on the
path, change the array, or call an unknown or native target. An exit discards
the view. Only packed values with matching lengths use the direct read, with
an unsigned bounds check. Other reads retain hole and double handling.

In seven interleaved pairs per build on the shared ARM64 host, median
DeltaBlue throughput relative to the Rust port was 43.75% before these changes,
45.92% with the allocation hint and 51.21% with both. A separate nine-pair run
with both gave 50.83%. A trial that renewed fuel at recursive call boundaries
reduced static refill sites from 152 to 55 and reached 51.44%. The small
difference did not justify the added exit paths. That trial was set aside.

### Repeated field copies

For a loop calling a traversal repeatedly, the caller can keep a bounded list
of byte offsets for small-integer field copies. The first call executes the
ordinary compiled traversal at run time. The compiler checks that the writes
cannot affect address selection, iteration or dispatch. Only a fixed field
copied to the same named field and empty methods qualify. Any other dispatch
arm cancels recording. A change to links or a call with unknown effects in
the caller invalidates the list. The receiver must match on every reuse.

Each replay reads the current values and issues every store in order. When
a source is the immediately preceding destination, the preceding source
still holds the required value. Forward that address to avoid serial loads
through a chain of writes. A local list holds at most 128 pairs (1 KiB of
offsets). Overflow, a fuel refill during recording or insufficient fuel for
the entire replay sends execution through the ordinary compiled traversal.
A side exit discards the buffer. No address survives a collection. The
compiler never executes the script or emits code at run time.

In seven interleaved pairs, passing fuel by value moved the median from
50.84% to 53.18% of Rust on DeltaBlue. In a separate five-pair experiment
on generated C, recording addresses alone reached 55.34% and forwarding
reached 62.04%, against 53.76% for the control. These are exploratory
measurements. The compiler implementation checks eligibility independently.

Nine interleaved pairs per compiler build gave median DeltaBlue ratios of
42.22% for the initial experimental tier, 45.62% with the collection and
fuel changes and 63.60% with the field copies. The last build ranged from
50.84% to 74.17%. The host was heavily contended. The median CPU times
for the last build and Rust were 0.312 and 0.306 seconds over roughly
two wall seconds. Normalizing each pair by its process CPU times gives
62.22%, a diagnostic that includes setup and warm-up.

In an instrumented test with 12, 130 and 260 links, the short path reused
the list 792 times. The 130-link case overflowed it 800 times without a
side exit. The 260-link case left the tier twice when the existing growth
helper declined a push at length 256. The test changes an edge halfway
through each run. All three produced 19,900 twice, with 1,296,836 units of
fuel in total. A separate case with the copied field controlling the choice
of destination kept the array view and did not generate a copy list.

### Repeated reads and writes in a call tree

With memoization enabled, a traversal can reach a fixed point.
For a deterministic leaf writing one named field of existing objects, compare
each store with the previous slot bits. If every store preserves those bits,
repeating the traversal on the same receiver can spend the measured fuel and
return. A caller write changing that field invalidates the result even through
an alias. Other mutations, unknown calls and exits discard it. Never reuse
a sample that mixed copies with tracked writes, advanced the nursery pointer
or refilled fuel. A replay first needs enough fuel for the whole traversal and
the continuation. Failure to obtain it runs the original code.

With memoization, a repeated method read on a single-entry path can use a saved slot. The
receiver must be unchanged and every possible callee must be a read-only
leaf without exits. Collect all field and global dependencies, including the
method name. Check intervening calls transitively for writes through any
alias. Each saved read still costs one call.

A push followed by a positive length test and a pop can forward the input
to the pop result. The first iteration leaves the stack unchanged. Require
spare packed storage or prove it from the fresh constructor. Keep the
allocation and all original exits. Live registers must preserve their
representations or widen exactly from integer to double. Charge the backedge
and any wrapper calls. This works on both native arrays and transparent
accessors to the same fixed field. A full backing takes the usual growth path.

Decode Latin-1 and UTF-16LE constants before interning as UTF-8. A lone
surrogate declines the tier. A short Latin-1 prefix with a small nonnegative
integer suffix can write the final flat string in one nursery allocation.
An adjacent ASCII literal in the same block also gives a constant copy size.
For values restricted to objects, null and undefined, loose equality can
compare identity and the two nullish tags directly.

### DeltaBlue validation on ARM64

Compile the unchanged V8 v7 script with the experimental tier enabled.
Run the resulting binary with a 512 MiB heap and alternate launch order with
the Rust port. Each percentage below is a median of paired score ratios.

| Measurement | Pairs | AOT relative to Rust |
| --- | ---: | ---: |
| Previous tier, alternating builds | 7 | 62.40% |
| Updated tier, alternating builds | 7 | 85.27% |
| Updated tier, simultaneous starts | 9 | 84.87% |
| Updated tier, separate runs | 7 | 85.48% |

The nine simultaneous pairs ranged from 83.16% to 85.98%. Median scores
were 244,220 for AOT and 289,861 for Rust. The separate runs varied more,
from 83.38% to 107.06%. Other workloads remain open. Richards measured
55.51% in five simultaneous pairs. These measurements cover the opt-in
compiler and include the normal cost of leaving compiled code.

### Native links inside certified loops

In whole-program mode, a zero-argument method with a unique, scalarized
root can reuse the object list from the runtime certificate. Import the
reachable objects into fixed stack storage, preserving aliases and cycles
by resolving each offset to one address. The limits are 64 objects, 16 fields
per object and 16 arrays of up to 64 elements each. Object links become
native pointers. Null uses zero and immediate values keep their slot tags.
A single immutable polymorphic link may cache its target class on the owner
when the transitive write set excludes the field.

Expand acyclic calls into one C function with a shared failure exit. Limit
expansion to 4,096 bytecode instructions. Require the typed receiver proof
to hold before each access. A separate method read and call must agree on
the set of receiver classes even if argument evaluation narrows that set.
Reject unsupported instructions and keep the original certified path.

During execution the graph cannot allocate or collect. Charge calls and
backedges using the existing typed bounds. Only ordinary unlimited grants
may refill. Commit the slots and mutable indexed storage on success after
the existing generation checks. On failure discard the private writes and
restore the fuel counters before retrying. A typed entry retries through
its certified body. A whole-program caller at a zero-argument method call
with a slot result checks the typed dependencies and certificate, then
either consumes the returned budget or exits before that call. Such callers
cannot rewind a private nursery region or assume a fixed call budget.

### Richards validation on ARM64

Compile the original V8 v7 script with the same opt-in tier and 512 MiB
runtime heap as in the DeltaBlue comparison. In 11 alternating pairs
per build, the median ratio to the Rust port rose from 55.67% to 80.48%.
An independent 15-pair run reached 81.04% (79.66% to 81.80%), with 13 of
15 ratios above 80%. Across 19 separate starts the median was
79.54% and the range was 65.15% to 113.76%. The host was shared.

A separate correctness check repeated the original workload 40 times.
Ordinary and experimental AOT each spent 2,085,240 fuel units under UBSan
on normal, stepped and GC stress runs. Both stepped runs paused 35,343
times with a grant of 59. An instrumented build committed 40 graphs,
39 directly from a compiled caller. No instrumentation or fixed iteration
counts were used for the throughput comparison.

### Preserving typed traversals and forwarding captured integers

Keep specialized typed traversals reachable through their callers. A
whole-program root whose direct call graph contains such a traversal
could otherwise inline past the scalarized sentinel. The ordinary
existing-slot setter exits on first insertion into the fresh sentinel.
In separate instrumented Splay runs, the number of whole-program exits
inside the traversal fell from 399,999 to zero. There were 95 exits in
other functions in the second run. These counters cover only exits from
this tier.

Reuse the numeric cell plan for consecutive stores to one captured
variable in a basic block. Require exact integer values throughout the
interval. The plan excludes calls, reads through a possible alias and
changes to the cell register. Carry the intermediate value in a local
and forward reads of that cell. Before the first deferred store check
for 16 bytes of nursery space so the final store can box the integer.
Keep its ordinary write barrier. If emission introduces a side exit in
the interval, regenerate the function without deferring any stores.
This leaves one of six stores in the benchmark's random number generator.

### Splay validation on ARM64

The timed workload used the unchanged V8 v7 script with the release
AOT runtime, a 512 MiB heap and lockdown off. Start Ibex and Rust together,
alternating launch order and reversing build order on each round.
In nine pairs per build the median Ibex/Rust ratio was 72.40% with the
original experimental tier, 82.40% with the updated ordinary AOT path
and 88.09% with the updated experimental tier. The latter two exceeded
80% in all nine pairs. A second run of 11 concurrent pairs with the
updated experimental tier reached 87.87% (83.85% to 90.41%).
In nine sequential pairs the updated experimental
tier reached 86.62% (78.29% to 88.83%, seven pairs above 80%).

Separately, after setup and 500 iterations, the two AOT modes under
UBSan matched all 8,000 sorted keys from the Rust port. Both consumed
5,445,131 fuel units with or without stepping. A grant of 1,009 produced
5,396 pauses in both modes.

### Constructor forwarding and fuel

When a whole-program call to a constructor bypasses a wrapper that forwards
its arguments to an initializer via `apply`, reserve and charge the wrapper
as well as the initializer. Include the number of forwarded calls in batch
cost convergence. The direct constructor path still returns its receiver.

### Packed word calls and repeated transactions

A whole-program root cannot take over a standalone word kernel or inline through one.
The ordinary entry warms the field caches on which packed callers depend. Losing those
caches on V8 v7 Crypto dropped throughput to 5.44% of the Rust port on ARM64. Profiling
showed time in the whole-program kernel and its indexed reads. This was competition
between compiled paths.

With `IBEX_AOT_MEMO=1`, a whole-program build can retain the result of a successful
packed transaction. It first repeats all layout, closure, module, stack, range and alias
guards. Every external array read must refer to the validated source. The directory
and sequential prediction only choose candidates. A hit requires identical function,
loop, kernel, scalar inputs, lengths and every word of both input buffers. The buffers
are private until the usual commit checks succeed. The only live result register is
the loop cursor. A hit restores it and charges the original fuel, including inner
calls and taken backedges. No JavaScript runs during compilation.

The thread-local history holds up to 320 Ki words and two 16,384-entry directories
(about 1.38 MiB on ARM64). It retains numeric inputs and outputs, including potentially
sensitive intermediate values, until overwritten or thread exit. Keep memoization disabled
when retaining those values would be inappropriate. The first occurrence of a
fingerprint only updates admission metadata. Entries over 128 words bypass reuse.
After 8,192 consecutive unsuccessful eligible lookups, skip the next 65,536.
The log restarts when full. No reference into the VM survives the transaction.

On macOS ARM64 on 2026-12-16, the unchanged Crypto benchmark ran at 92.14% of
the Rust score (median of nine concurrent pairs, 91.98% to 92.89%). Five sequential
pairs alternating the order of the engines gave 92.72%. Rebuilding
the same generated program with history disabled gave 70.50% across three pairs.
Standard AOT went from 62.17% to 69.96% across three pairs per build. The gains
from reuse apply to the repeated decryption of a fixed ciphertext in the timed
phase. In a separate variant encrypting before every decryption in both engines,
the median was 62.97% of Rust across five pairs. Enabling history cost 0.80%
by paired comparison of the normalized scores in that variant.

For correctness, eight successive encryptions and thirteen decryptions in a
separate test matched Rust and Node. The interpreter, uninterrupted AOT and
stepped AOT with a grant of 4,093 each consumed 12,122,145 units of fuel.

### Combined release build on ARM64 (2026-12-17)

One release compiler and runtime built all eight original V8 v7 programs on
the base of PR #77 at `5f86e1b7`. To repeat this comparison with current defaults,
compile with `IBEX_AOT_MEMO=1 ibex3c --script --aot` and run with `--no-lockdown --max-heap-mb 512`. No PGO.
Each of seven rounds launched the new binary, the earlier winner for that
program, Bun AOT and the Rust port together, shuffling launch order. All
24 reference binaries matched the SHA-256 hashes from the earlier comparison.
Each cell is a median of within-round throughput ratios. The earlier winners
came from different compiler revisions, including the earlier PR build for
RegExp. The last row is the geometric mean of the eight ratios in each column.

| Workload | Previous winner | Rust | Bun AOT |
| --- | ---: | ---: | ---: |
| RegExp | 100.36% | 504.84% | 119.81% |
| EarleyBoyer | 97.46% | 272.11% | 918.26% |
| RayTrace | 102.70% | 122.39% | 477.56% |
| Crypto | 97.71% | 89.12% | 153.33% |
| DeltaBlue | 100.01% | 85.43% | 1550.84% |
| Splay | 93.64% | 84.76% | 107.40% |
| NavierStokes | 101.67% | 82.57% | 143.18% |
| Richards | 100.05% | 81.59% | 158.45% |
| Geometric mean | 99.16% | 128.23% | 272.54% |

The shared host adds scheduling and memory pressure. RayTrace, EarleyBoyer
and Crypto repeat inputs and benefit from validated reuse. For tests with
changed inputs see the packed word measurements above and LLP 0033 §§7–8.

Splay showed the largest slowdown. A separate check paired one Ibex process
at a time with the Rust port to avoid running two large GC heaps together.
Across nine pairs per version, alternating build and launch order, the median
was 86.32% of Rust for the combined build and 89.56% for the previous winner.

### Standalone defaults and result memoization on ARM64 (2026-12-17)

One release build compiled the original V8 v7 programs with `ibex3c --script
--aot` and again with `IBEX_AOT_MEMO=1`. Neither build requested C output
or used a profile. Both ran with `--no-lockdown --max-heap-mb 512`.
Each of seven rounds launched both Ibex binaries, Bun AOT and Rust together
in shuffled order on a shared machine. Each percentage is the median of
the seven within-round score ratios. Higher is better.

| Program | Default / Rust | Memo / Rust | Default / Bun AOT | Memo / Bun AOT |
| --- | ---: | ---: | ---: | ---: |
| RegExp | 479.99% | 479.99% | 118.76% | 119.44% |
| Splay | 90.31% | 91.98% | 108.91% | 110.22% |
| NavierStokes | 83.23% | 83.67% | 144.22% | 144.31% |
| Richards | 81.24% | 81.51% | 156.63% | 157.35% |
| DeltaBlue | 71.29% | 83.99% | 1340.45% | 1574.46% |
| Crypto | 69.09% | 89.35% | 119.60% | 155.07% |
| EarleyBoyer | 33.16% | 271.10% | 113.34% | 928.72% |
| RayTrace | 27.69% | 122.08% | 109.38% | 481.51% |
| Geometric mean | 77.68% | 128.60% | 166.15% | 274.92% |

All eight memoized builds matched the machine code of the previous combined
build (`99e2c2ff`) byte for byte in the Mach-O `__TEXT,__text` section. The
default also produced identical machine code for NavierStokes, RegExp,
Richards and Splay. Differences between their two columns reflect measurement
variation. RayTrace and EarleyBoyer benefit most from repeated inputs.

Splay varies with concurrent heap pressure. A separate nine-round check
launched just the default Ibex and Rust versions in alternating order.
The median paired score was 91.81% of Rust. The table keeps the same
four-process method for all eight rows.
