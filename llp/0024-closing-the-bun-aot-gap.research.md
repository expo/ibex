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

## 11. Typed tier (2026-12-12)

Ordinary AOT compiles each function alone. Every call builds a frame and every property access checks a cache. The typed tier compiles a call tree as C functions that call each other directly, with registers in C locals and fields at fixed offsets. It covers prototype methods, global functions assigned once and nested closures. It is built from the script alone, without running it.

`closed_world.rs` finds the classes of the script: constructors, their fields in slot order and their methods. It then propagates the classes that can reach each field, parameter, return value and global. These sets are predictions. They only choose which checks to emit.

### 11.1 Entry

Loops of ordinary code stay as they are, because even one extra compare in a small loop changes its time noticeably. A function enters its graph only where it starts, and only after a sample suggests that the entry will pay. The initializer word of `FuncExecMeta`, unused outside module initializers, holds that state. A refill of fuel at one of the function's own loops marks it. Functions that call themselves or an unknown target can use up a slice without a refill in their own frame, so roots of that kind that are not methods also try the graph on their eighth call, even when the calls are short. A failed guard makes the function wait for 16 more refills or 1,024 calls, and so do runs that on average are too short to pay for the entry checks. An entry counts as 28 units of fuel: small programs win its time back after 10 to 33. A pass of a loop is one unit however long its body is, so the fuel of a root is multiplied by one for every eight instructions in its shortest loop, at most by eight. A function may owe the price of eight entries and bank the work of one slice, so a recursion that does most of its work in a few long runs stays in the graph between its short ones. An entry that repeats the full check of all witnesses owes that time as well, and any wait that follows such a check is longer, up to 1,024 refills or 65,534 calls. The check repeats at every entry until the first minor collection moves the global object out of the nursery, and whenever two VMs take turns. One wrong guess costs a function the same wait, although 1,024 calls can be much less work than 16 refills: an exit builds frames and resumes in the middle of ordinary code, and what it met is likely to come back. All paths have the same effects, fuel and stack limit, so this state changes only speed.

A function with a loop that ordinary AOT already replaces, such as a counted, affine or record loop, keeps that loop and gets no graph. A property loop does not count: the graph compares a pointer with several shapes and runs it as fast. One exception is a single loop that fills an array parameter. Other typed functions may call it for a tagged array of at most 1024 elements.

The first entry checks every global, class and method that the graph relies on and records each word it read as a witness. Later entries compare the witnesses of their own call tree, after checking that no prototype changed and no major collection ran. A minor collection can give another object an address in the nursery, so a witness counts only once neither its place nor the object it holds lives there. The learned state is static C data. It belongs to one VM and one module instance at a time. Another VM, or the same VM after a reset, starts over, and a thread that finds the state in use runs ordinary code.

A profiler, a deadline, an interrupt or a preemption check needs exact positions. The graph is not entered while one is active.

### 11.2 Classes and allocation

The first instance of a class supplies its layout: a plain object with exactly the expected writable inline fields. Objects that are prototypes, frozen, in dictionary mode or with an unknown own property never match, so an own property cannot hide a method and a store cannot replace one. A check covers at most four classes. Two classes that share one prototype are told apart by nothing, so neither enters the graph then. Among classes that a check already allowed, the shape decides and not the whole header, because instances of one class can differ in inline capacity. A class whose instances add fields later has a family of shapes, learned from the shape table as they are met. A table gives the slots of every field for each of them. Objects that gained the same fields in another order follow each other at random, and a comparison with each likely shape would mispredict half the time. A register keeps the shape it was checked for across stores. Only a store that adds a field reads the shapes of all checked registers again, because another one may hold the same object.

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

Argument and return proofs can travel through a chain of small functions. When a parameter proof changes, regenerate its function. When a return proof changes, regenerate its callers. Limit these intermediate rebuilds to four times the graph’s instruction count and scan summaries at most 16 times. Before emitting unchecked field loads, regenerate every body with the final calling convention and write sets and confirm the same argument and return summaries. If any summary differs, a body is rejected or the solver runs out of budget, discard the interprocedural proofs and emit guarded bodies.

### 11.8 Numbers in registers

Bodies of 11.3 hold raw slots, where a number that is not a small integer is a pointer to a box. Methods that compute with such numbers get another kind of body (`typed_num.rs`), and so do the methods that call them or are called by them. `closed_world.rs` follows where a constant, a division or `Math` can produce one.

A register is a slot and a double in C locals. While the slot holds a reserved value, the double is the value, so a number gets its box only when it is stored into an object or passed to a parameter that is not always a number. Next to each register stands the class its object was last seen to have. The emitter tests a class at every use and Clang removes the tests that repeat, so the emitter follows no facts of its own. A property of an object of unknown class is read through the last shape seen at that place.

Classes can also be made by a function that returns a closure, can sit under a longer property path, and can get their prototype as one literal, also one that passes through a call such as `extend(new Base(), {...})`. `new` runs the constructor on C locals and allocates the object last. A failed check inside the constructor repeats the whole `new` in ordinary code, because nothing outside has seen the object. This also holds for a constructor that only does `this.m.apply(this, arguments)`. Entry then checks that `m` has no own properties, that `apply` is the builtin, and that ordinary code has already built an arguments object of that length.

An object on the path to a class can itself be an instance of a class. Entry checks each path once, so a store to a property named on any path goes to ordinary code, like a store to a global that names a class.

These bodies come once, since they compare numbers of every kind inline.

## 12. Calls, captures and property access in ordinary code (2026-12-18)

On application code such as a React list, server rendering and an HTTP router, most time of ordinary AOT code went to the cost of simple operations: entering a function, copying its captured values and reading named properties. These changes make those operations cheaper for every function. They need no types and assume nothing about the program.

### 12.1 Register entries

Every compiled function has a body that Clang inlines into one `_run` function, and two ways in. The runtime calls the plain entry with a frame that is ready. Compiled code calls the `_reg` entry with the closure, `this` and up to four arguments in registers, and gets the value and the status back in registers. The caller writes the half of the next frame that describes the return: destination, argument count, saved PC, registers and caches. The callee writes the rest, because it knows its own register count. The frames array has one spare record, so the caller may write before the callee checks the limit.

A table of register entries per module, indexed by function id, replaces the load of `aot_fn` at a call site. The site checks that the value is a closure of the current module. A missing entry, as for natives, proxies, class constructors, interpreted functions and other modules, goes through `ibex_aot_reg_slow`, which has the same signature. The entry itself goes there when the stack, the depth or the fuel does not allow a direct start. Frames, fuel and the depth limit are the same as before. The direct copy checks for at least four writable words. The frame occupies exactly the larger of the argument count and the bytecode register count. Shorter windows can take the slow entry at the stack limit. Every call records its instruction length alongside the destination so a suspended throw can unwind at the original PC.

The table is fixed when the module is built. A host that leaves `aot_fn` empty for a function keeps the runtime from entering its native code, but compiled callers still call it directly.

In full builds of non-entry functions with a loop and at least four call sites, use register entries for direct calls to predicted non-leaf functions. Keep the existing policy for unknown callbacks, leaves, constructors and calls with contiguous argument frames. Selective builds and profile-hot functions retain the previous thresholds. Count calls across the function because the expanded frame setup contributes to the whole body’s size. Changing all sites together more than doubled the time of a four-callback loop on ARM64. Selecting sites individually left the callback and constructor controls byte-identical in generated C and removed four expanded recursive calls from MiniReact.

Calls with more than four arguments keep the older path.

Calls from compiled code through `map`, `some`, `call` and similar natives used to lose their fast path after 64 nested native frames. React server rendering nests deeper than that and gains 7 to 8% from keeping the fast path up to the limit of 256, which applies to every compiled call. Results, fuel and the depth of the `RangeError` do not change. On macOS ARM64 254 levels of `map` and `call` fit in a native stack of 192 KB, as before.

### 12.2 Captures are read where they are used

A function used to copy all its captured values to registers at entry. On the React list 84% of them were never read on the path that ran. A capture slot does not change after its closure is created, so a register that holds one capture for the whole function can be read from the closure at each use. It then needs no spills or reloads. Only cells and objects are decoded in place, because a function can read its captures in hundreds of places.

The AOT compiler keeps the verifier’s cell mask for each function. A slot required to hold a cell can be expanded directly, including when a closure only forwards the cell to another function. This applies to entry copies, reads at the point of use and frame reconstruction on a pause. The slot holds the cell pointer, and the mutable value inside the cell is still read separately. Slots without that proof retain the object tag check and general unpack fallback.

A register qualifies if its only definition is a capture load in the entry block, and neither a loop nor a call that takes its arguments from the frame reads it. Before the interpreter takes over a frame, for a fuel pause or a call that it has to finish, the skipped captures are written to the frame. Async functions and generators keep the copy at entry, and so do the copies of a function that resume after a graph exit.

### 12.3 Property access

A named property cache hit decodes objects, small integers and strings inline. The object test comes first for chains of reads. The shared unpack helper handles every other tag. Unlike a closure slot, a JS property cannot hold an internal upvalue cell, so these sites can omit the string-versus-cell selection.

The first cache entry of a read or a write of an own inline slot is checked with one 64-bit comparison of the shape, the entry kind and the cell kind. Large functions now have this check inline, with the store and the other cases in shared helpers. On Apple ARM64 those helpers preserve most registers, so a rare call does not make its caller save every live value. Other targets use the normal convention, because the runtime library may come from another compiler there.

A read such as `exports[key]` that finds a getter in the cache calls the getter directly instead of entering the runtime. Such a getter call is free of fuel, as in the interpreter. With limited fuel the read stays in the runtime, so a fuel slice never ends inside the getter. Without a limit an interrupt can still pause the program there, as it can in a getter behind `o.x`.

For a named read the getter costs one entry tick. A cached same-module
getter compiled by AOT may return its receiver or a present tagged array
element from a capture through the interpreter's verified leaf probe.
Read the live capture on each hit, retain the guest stack and depth limits
and leave at least one tick for the continuation. Keep the ordinary frame
for an indexed descriptor, a hole, collection stress or a refill.

An immediate branch on a named read or comparison to undefined can
select a negative cache probe. Require a live absence entry for the
receiver's shape and prototype epoch. For a megamorphic read, also match
the module and atom. Strings and functions use their synthetic shapes
only with the ordinary prototype rules. A failed test always continues
to the full lookup, including getters.

Check the first matching entry of all four even if the first entry at
the site was a hit. For a function with its own properties object and
the standard function prototype, use the properties shape tagged with
bit 30, as in the shared property lookup.

After a literal allocation a compact property write can check the first
two transitions inline. The allocation only selects the probe. Require
an ordinary object still in the nursery, the current shape and prototype
epoch, an inline addition and enough slot space before updating the
value and shape. A nursery destination needs no old-to-young barrier.

## 13. Where specialization paid off in five application studies (2026-12-22)

The strongest result came from keeping a group of typed-array operations
and calls together while preserving a way to resume the original code.
The [addition-order fix](0004-aot-native-compilation.rfc.md#ordered-typed-reductions)
is implemented. The timing results below describe isolated experiments
on an Ibex3 C11 development build. They measure opportunities for code
generation. No benchmark-specific fast paths ship with these results.

### 13.1. Edge legalization in Spatial

Delaunator inserts a point and flips nearby edges until the triangles
satisfy the Delaunay condition. A hand-lowered insertion loop ran in
0.83 ms versus 1.31 ms for compiled Bun 1.5.0. The full application
still took 3.37 times as long as Bun. The smaller `_legalize` helper
accounts for about 61% of the larger region's instruction savings.

A second experiment kept the guest unchanged and checked callee and
property identities, frame capacity and all 15 pairs of effective byte
ranges for the six typed views. Before each write it logged the previous
word and address, including changes to the edge stack. If a guard failed
or a guest charge would trigger a poll, it reversed the writes and let the
original body execute. A successful shortcut never crossed a poll.

**Check a field only on the path that needs it.** Requiring a warm
`_hullStart` cache entry on entry rejected every call on two alternate
inputs. The hull repair that reads it was rare enough to leave the
cache cold. Deferring that check restored the gain on both inputs.

| Whole application vs stock Ibex3 | Original | Alternate | Third |
|---|---:|---:|---:|
| Guarded legalization, fewer retired instructions | 27.80% | 26.94% | 26.49% |
| Guarded legalization, less warm time | 21.92% | 20.55% | 20.34% |
| Also specialize each RBush comparison, less warm time | 23.05% | 20.46% | 21.54% |

The last row comes from a separate paired comparison. Forcing rollback
after tentative writes in 163,726 calls preserved output and fuel.
The complete topology transcript matched Node on 20 cases. All 978
observed poll events on the original agreed with the control. The
experiment relies on verified guest code, coherent caches and exclusive
access between polls. A compiler still has to establish those conditions.

### 13.2. Call targets and the work behind a call

In a synthetic Float64Array sum, one callback was loaded before each
traversal. Adding an unused fifth function to the table while keeping
the index in 0–3 made the loop 4.72 times slower on Bun AOT canary
a4f705de7. Repeating the first function in that slot kept it fast.
A separate function with an identical body triggered the slowdown.
Testing the captured callee outside the loop and cloning the loop into
each known arm recovered the speed. The generic fallback still matters
when an entry is replaced.

The real RBush workload made 88,561 comparisons in 417 calls to
`quickselect` per batch. Checking the target at each comparison and
exposing the guarded property reads and subtraction saved about 1% of
warm time. Selecting the target just once used 0.24% fewer instructions
than checking each time but spent 1.31% more cycles on the original.
The incremental warm saving from the per-use version on top of edge
legalization was 1.03%, 0.56% and 0.77%. The middle interval included zero.

A separate MessagePack source experiment expanded direct numeric view
reads inside the decoder. It saved 0.52% of process instructions.
Expanding header handling alone saved 5.87%. Together they also exposed
the nested byte read, saving 10.62% on isolated decoding, 10.04% on
changed records and 4.97% on the full Protocols application in two runs.
Keep the original method lookup, exception order and position at a
failed read unless proofs allow removing them.

### 13.3. Allocation and string lifetime

- Passing the captured cell directly into a rooted child frame removed
  19,210 immediate async closures across 3,600 Hono requests, about
  171 bytes per request. Two runs saved 0.24–0.25% of instructions
  without a consistent warm-time gain.
- Returning parent-backed Latin-1 views starting at nine bytes had no
  clear timing benefit on Hono, PostCSS, Protocols or MiniSearch.
  Retaining 15 bytes from each of 200 distinct 49,152-byte strings
  raised peak footprint from 4.60 to 11.81 MB and exhausted an 8 MiB
  heap that handled copies. Populating cold ASCII cache entries
  independently saved 0.92–0.95% of instructions on PostCSS.

### 13.4. Measurement and numerical controls

Fresh processes ran in randomized paired blocks on a shared M1 Max with
Apple Clang 21 and Node 26.15. The first block was discarded. Guarded
legalization used ten retained blocks, the combined application twelve,
and the other primary comparisons twenty. Application warm times use
medians of the final ten of thirty batches. The separate decoder study
uses batches 2–30. Instruction counts cover the process. Small timing
effects on a shared machine warrant replication.

Floating-point cancellation invalidated an apparent 0.026 ms reduction.
Strict compiler flags alone did not prevent a forced vectorization or
interleaving hint from changing addition order. Omitting both hints for
loop-carried arithmetic allowed Clang to vectorize independent operations
while preserving the sequence of additions. On three programs across 28
fuel settings, the fix reduced mismatches against Node from 37 to zero
with all 84 fuel totals unchanged. The regression test is
`typed_reductions_keep_javascript_addition_order_across_chunks`.

## 14. Automatic typed regions and their costs (2026-12-22)

A follow-up on an Apple M1 Max ran ten frozen applications against
compiled Bun canary `eb769f9e4`. Counting one warm batch per application,
the median paired excesses of ordered Ibex3 C11 summed to 221 ms.
Prettier contributed 36%, Protocols 16%, MiniSearch 12% and Spatial 10%.
All ten were slower than Bun. The separate five-batch scripts for
Prettier, Protocols and GraphQL repeated their original data because
`Date.now() === 1` was false. Those runs were excluded from the 221 ms
total. See §15 for a repeat with the alternate data selected.

In separate isolated experiments, a pass over the Ibex3 bytecode graph
generated checked C for supported paths without using guest names or
preset byte offsets. The static version kept short arithmetic leaves
in native doubles, reused checked field and callee facts and restored
typed writes in reverse order before returning to the original body
on a failed guard or poll. Observations of typed view kinds and call
targets helped most in FFT. Both versions checked assumptions at run
time.

| Process instructions saved against the matching stock executable | Static | Profiled |
|---|---:|---:|
| Spatial | 18.6% | 21.3% |
| Spatial, alternate | 18.0% | 20.6% |
| FFT | 3.7% | 15.3% |
| FFT, changed signal | 3.7% | 15.3% |
| wgpu-matrix | 69.6% | 73.3% |

The automatic pass could compile the edge helper. Unsupported effects
still blocked the complete insertion loop. With the manual insertion
prototype in §13, nearest-point queries, RBush bulk load and range
queries accounted for 68–73% of remaining time over Bun canary
`a4f705de7`. Retaining signed edges and unsigned vertex indices in
the existing read-only walk saved 42% of the nearest phase. On three
inputs without phase timers the whole application's cycles fell
11.9%, 14.7% and 11.4%. This treatment kept the same prefix commit,
replay and budget boundaries. These results overlap with the automatic
experiment and cannot be added to it.

A different tradeoff appeared in the slot decoder. Guarding common
tags at a small set of hot sites and outlining cold sites reduced
guest object text 8.7–11.3% across four applications and two alternate
inputs for Hono and Spatial. Instruction savings were only 0.7–1.9%. Boxed numbers accounted
for over one fifth of the traced inline own-property reads in Spatial
and MiniSearch and under 0.4% in each of the other eight applications.

Keep the ordered arithmetic default from §13. An exact binary-grid
check on at most 512 terms halved the time for 16-bit PCM in dsp.js
RMS. It rejected the 24-bit recording, and none of the 13 application
bundles contained an eligible emitted recurrence. The unchecked
version changed 64 recorded 24-bit results.

These are desktop research prototypes. Host contention affected
elapsed times. The raw blocks and replay instructions are in the local
`target/bun-aot-0038.007/` package.

## 15. Keeping indices and typed values in native registers (2026-12-22)

With only the five-batch selectors reversed, Node produced different
results on each bundle. Both compiled engines matched those results.
Across 12 retained pairs on calls 2–5, ordered Ibex3 took an extra
39.07 ms per batch on the Prettier classes, 28.53 ms on Protocols
and 19.42 ms on GraphQL. In a separate instrumented comparison,
constructing the document tree accounted for 54% of Prettier’s excess
on the original handlers and 52% on the classes. Measure the cost of
the path getter and its argument adapter together.

Two static C11 optimizations from [LLP 0004](0004-aot-native-compilation.rfc.md)
now use existing typed-array guards. Neither requires training.

- Keeping exact signed and unsigned indices through the read-only walk
  cut process cycles by 6.0%, 8.8% and 7.1% on three Spatial inputs.
  All 54 pairs saved cycles. These runs used the original insertion
  code. The 42% in §14 is for one phase of a separate prototype.
- Checking Float64 views and subscripts for a straight-line region
  ending in a return brought wgpu-matrix from 15.43 to 2.36 ms per
  batch. Compiled Bun took 7.39 ms. On two FFT signals Ibex went from
  5.60 to 4.52–4.53 ms, still 6.5–6.7% slower than Bun. These are
  separate kernels outside the ten applications. Across the ten,
  only Spatial had different generated C.

These are M1 Max measurements against the same Bun canary as §14.
All 98,304 words in each of the three output snapshots agreed with
Node. A separate return-path test exposed a captured value that had
never been loaded. The walk now replays the final iteration when a
return depends on that lazy load. The local observations and checks
are in `target/bun-aot-0038.008/`.

## 16. Stop the read-only region at the call (2026-12-22)

A separate automatic pass recognizes a group of indexed reads used
to prepare arguments. In Spatial it selects four triangle indices
and eight coordinates before `inCircle`. It checks all views and
subscripts before publishing any registers, then runs the ordinary
call. This preserves callback effects and avoids a rollback buffer.
The compiler needs no knowledge of the function or source names.

We ran another 12 balanced blocks per input, now comparing four
executables on unchanged Spatial. Percentages are medians of ratios
within blocks. Each process ran 30 calls and matched Node. All three
Ibex builds agreed on fuel.

| Measure | Original | Alternate | Third |
|---|---:|---:|---:|
| Extra cycles saved over integer walks alone | 11.10% | 10.94% | 11.29% |
| Both changes, cycles saved vs stock | 16.44% | 18.76% | 17.48% |
| Both changes, instructions saved vs stock | 15.85% | 16.00% | 15.36% |
| Both changes, calls 2–30 time saved vs stock | 17.70% | 20.60% | 18.64% |
| Both changes, calls 2–30 time / compiled Bun | 4.54× | 4.48× | 4.65× |

Every pair saved cycles and instructions against both Ibex controls.
The combined executable grew 1,536 text bytes over stock. In separate
diagnostic runs, all 3,596,130 attempts reached the call through
the new path. The last ten calls were especially noisy on the shared
host. The 95% paired bootstrap intervals for their savings over stock
were 0.75–15.33%, 10.09–56.65% and 12.28–44.48%. The local records
are in `target/bun-aot-0038.008/interior/`.

## 17. The FFT gap inside native code (2026-12-22)

A native loop can still pay to check, box and recover each value
separately. The earlier pass handled the return and call sites. It left
two large blocks in the middle of the transform on that per-access
path. Each reads eight output values and six coefficients. The output
is a fixed Float64 view. The coefficients are in an ordinary JS array.

[LLP 0004](0004-aot-native-compilation.rfc.md#typed-suffixes) now also
covers blocks ending at a branch. Resolve the views once on entry,
check each subscript and keep the numbers in registers. A packed array
of doubles can supply read-only values when ordinary indexed access is
proved. Keep the four or eight stores private until the last check,
then write in bytecode order. A failed check can retry the ordinary
block from its first read. Rejoin **before** preparing the branch,
including cache resets needed when entering another loop. A test
entering a second loop twice with different arrays got 100 instead of
550 when the rejoin skipped that reset.

We compared the compiler at `4c348df6`, that compiler with this change
and Bun `1.5.1-canary.1+eb769f9e4` built with `--compile --aot`. Both
signals run the same program on Apple arm64. Each of 20 randomized
blocks after a primer starts a process per signal and build. Time is
the median of calls 21–30, then the median over blocks. Ratios pair
within a block. Intervals use 5,000 paired bootstrap draws.

| Signal | Previous Ibex | New Ibex | Bun | New / Bun time, 95% interval | New / Bun process cycles |
|---|---:|---:|---:|---:|---:|
| Original | 4.521 ms | 2.395 ms | 4.244 ms | 0.564 [0.562, 0.566] | 1.018 |
| Second | 4.523 ms | 2.391 ms | 4.239 ms | 0.564 [0.563, 0.565] | 1.014 |

**The kernel wins. Whole-process time is close.** Ibex won the timed
region in 20 and 19 blocks respectively. Process wall ratios were
1.012 [0.929, 1.176] and 0.988 [0.955, 1.094]. In a separate instrumented
Ibex run on the original signal, 30 calls fell from 2.205 to 1.272
billion instructions. The JS function that summarizes every output
after the timer still spent 794 million instructions and 206 million
cycles. The optimized measured work took 241 million cycles. We did
not measure Bun's phase breakdown.

All timed checks matched Node. Separate snapshots matched every one
of 98,304 words on each input. Both Ibex builds spent 6,845,508 fuel
on each timed program. Forcing an exit on alternating visits just
before the first write also matched. Stepped runs preserved pause
counts, including a grant of one on each snapshot. The added pass
changed only the two signals and their snapshots among 16 emitted C
comparisons, including ten applications and the matrix controls.
The local evidence is in `target/bun-aot-0038.009/fft/` and `reach/`.

A second 20-block run with the cache-reset fix and the release runtime
rebuilt on `505aed87` reproduced both results. Ibex took 2.393 and
2.389 ms to Bun's 4.246 and 4.244 ms. Both kernel comparisons won all
20 pairs. Process wall ratios were 1.037 and 0.973, both intervals
still spanning one. All 16 generated C files were byte-identical to
the earlier candidate. See `target/bun-aot-0038.009/confirm/`.

## 18. Calls inside getters and stores at loop backedges (2026-12-22)

Two compiler changes reduce work in ordinary JavaScript. Both use
local bytecode proofs and check current values at runtime. Neither
requires a workload profile.

**Rest forwarding on ARM64.** Prettier calls a selector through
`call` and invokes the selected relative-index reader through `apply`.
The selector loads element zero of a captured array. Returning the
capture directly would miss every call at the hot wrapper. Checking
the current element lets the [entry guard](0004-aot-native-compilation.rfc.md#rest-forwarding)
replace two child calls. It keeps the getter, live stack read, rest
allocation and two ticks. The full-text witness matched Node on
handlers, classes and JSX, including newlines.

| Eight paired processes per input | Instructions before → after | Paired saving, 95% interval | Cycles saved |
|---|---:|---:|---:|
| Handlers, 30 calls | 41.07 → 36.08 billion | 12.16% [12.14, 12.17] | 10.76% |
| Classes, 5 calls | 3.89 → 3.28 billion | 15.56% [15.54, 15.59] | 12.63% |

Compare fuel within each grant. Even before the change, unlimited
handlers spent 72,816,062 units and a finite grant of 100 million
spent 73,492,891 without pausing. A separate 12-block run reproduced
the instruction saving. The paired warm time ratio against compiled
Bun was still 5.24 [4.27, 6.94]. Host load was high enough for the
new/old time interval to include one. Hono was the only other program
in the ten-app suite with a new entry check. Its instruction ratio was
1.0002 [0.9997, 1.0013].

**Indexed writes.** On a taken backedge, the [walk](0004-aot-native-compilation.rfc.md#indexed-buffer-walks)
can commit one to four staged stores in order after all reads and
checks. It can reuse the checked views for up to 256 paid turns.
Tests cover overlapping buffers, a later miss, cooperative interrupts
and edits while paused. A single-turn limit made sparse worse than
disabling the walk.

| New JS kernels, calls 2–16 | Previous Ibex | New Ibex | Compiled Bun | Paired iPhone SE saving vs previous Ibex |
|---|---:|---:|---:|---:|
| Weighted disjoint sets | 4.967 ms | 2.250 ms | 0.633 ms | 55.62% |
| Sparse linked vector | 2.331 ms | 1.305 ms | 0.835 ms | 45.83% |

Mac timings include setup and checksum. We compared 20 fresh blocks
on Apple arm64 with `4dbeab1a` and Bun `1.5.1-canary.1+eb769f9e4`
using `--compile --aot`. The phone used 12 balanced foreground
pairs. Spatial still emits identical C. It has reads between writes
and multiple backedges. Separate phase measurements attribute 81%
of the remaining weighted gap to queries and 92% of the sparse gap
to setup. See `target/bun-aot-0038.010/` for raw data and replay.

## 19. Loops on unboxed registers (2026-12-19)

Ordinary code keeps every register as a boxed value and opens an array again at each access. Special loop emitters avoid that for single loops of a few known shapes. This pass works on any loop nest without exception handlers. It emits a second copy of the nest, in which a register is an `int64_t` with a known range, a `double`, a condition or a boxed value, and an array is a base, a length and an element kind.

### 19.1 Forms

One walk over the nest computes the form of every register at every label and repeats until nothing changes. Ranges widen in steps. A branch or a passed bounds check narrows them. Integer arithmetic whose range stays within 2^53 needs no test. Wider results become doubles, unless a use asks for an integer. Those are tested once.

Guesses come from the uses in the whole function: an index, an operand of a bit operator and a counter ask for an integer, other arithmetic for a double. Two facts come from the same analysis. If no use can tell -0 from 0, a product needs no test for it. If only bit operators use an element, it is loaded with `ToInt32`.

### 19.2 Guesses and exits

Nothing in the copy can start a collection or run other JavaScript, so arrays stay open and prototypes stay as they are. A value that does not fit its form leaves for ordinary code at the start of the same instruction, with all registers boxed again. Nothing is undone or repeated. Property reads use the caches of ordinary code and leave where those do not match. Stores into an array may append within its capacity or fill a hole where no inherited setter can run, because the storage stays in place. Everything is checked before such a store, so it never runs twice. Others leave. An array that fails to open has length 0, so every access to it leaves.

Each backward jump costs the same fuel as in ordinary code and refills the slice at the same place. A nest may fail four times in one activation before it is given up. An exit after more than 16 backward jumps does not count.

An innermost loop has another copy for the case that all its arrays hold doubles, without a test of the element kind at each access. The kinds are tested where the copy is entered, which happens only where all its arrays are open. The copy exists only if the loop assigns none of the registers whose arrays it uses, and each array is open in the local of its own register, at the head and where the copy is entered: an array can only be opened again through its register, and then it is the same array. Appends and filled holes keep the kind. Builds with UBSan check the kinds on every turn.

A nest needs at least one element access or typed call, and at least as many element accesses, number operations and typed calls as property reads. Walks over properties gain little, and in large functions their copies cost more compile time than they save: on a React list 43 nests added 6.6% of compile time.

If Clang can vectorize a loop in the nest through another emitter, or rows can be interleaved, the nest keeps ordinary code around that loop. On shifted reads and unit-stride cursors that code is about ten times as fast as a typed copy, whose exits prevent vectorization.

### 19.3 Calls

A function with a loop and no calls that a nest may call gets a typed copy of its whole body, with unboxed parameters and result and no frame. Smaller functions gain too little for the copies they need. The target is a guess from the method name, the global name, a function in the same or an enclosing scope, or a method that a function installs from its parameter, resolved through the direct calls of that function. The code compares the function id of the actual callee.

The copy follows the same rules as a nest and cannot start a collection, so the caller keeps its arrays open across the call. If a guess fails before the copy has stored anything or jumped back, the caller makes the ordinary call instead. Later, the copy writes its registers to the frame that the call would have had. The rest of the function then runs there, in a separate copy that starts at that instruction, and the caller goes on in ordinary code. The copy does not call other functions.

## 20. Direct regular expression calls (2026-12-19)

Half of the time of a short `re.exec(s)` was spent around the matcher: the general native call, rooted handles, and a match array that often nobody reads. A call site whose property is named `exec`, `test` or `replace` now first calls `ibex_aot_call_regexp` with the live callee, the receiver and the arguments. The name only picks the site. The runtime compares the callee with the built-in, and checks that the regular expression is ordinary, that `RegExp.prototype` is unchanged and that `lastIndex` is a small integer.

The entry never collects, never calls guest code, and writes `lastIndex` and the fuel only after the result is final. So the caller does not spill its registers. Any doubt declines without a trace and the ordinary call runs: limited fuel, a deadline, a host interrupt or poll, a callee with a bound capability, long text, more than 4,096 steps, no room in the nursery.

Compact code (§24) calls the same entry for these three built-ins, with the same fact about the result below. A `test` of a simple pattern goes to the C scan of the ordinary call first, which takes a third of the time.

The compiler passes one fact from liveness, whether the result is read. An unread `exec` runs the matcher and updates `lastIndex`, but builds no array. An unread `replace` with a text template builds no text. Both pay the same fuel as the interpreter. The entry uses the trials the interpreter already has for unread results and short repeated matches (LLP 0003, section 2). A result is skipped only when the largest possible one fits the free nursery, because the ordinary call would otherwise have collected or run out of memory. For a template that is every match times the template times the text, or times one for an empty text.

Compiled V8 v7 RegExp needs 70% less CPU time on x86-64: 60 rounds take 0.49 s instead of 1.65 s, as in the interpreter, which had these trials before. Marked gains 3%. The other applications stay within 3%, and most of that is noise. C code per literal was measured against an earlier matcher and left out: it would have replaced 21% of the remaining time of V8 v7 RegExp and 7% of the matcher time of marked, which builds most of its patterns at run time.

An undo log of single writes, instead of a copy of the captures on the first write after a choice, was also measured and left out. No application gained. One alternation with many captures ran 10% faster, but three long loops around captures ran 2.5 to 10 times slower and held 60 to 130 MB where the copies need 6 to 37 MB.

## 21. Reuse checked views through a caller and an initializer (2026-12-22)

The weighted disjoint-set loop spends most of its time in short queries.
The sparse traversal spends more of its avoidable time initializing the
index. The [caller](0004-aot-native-compilation.rfc.md#indexed-buffer-walks)
now keeps a checked view across repeated queries. The unboxed loop can
[write into a fixed 32-bit integer view](0004-aot-native-compilation.rfc.md#indexed-integer-views).
Both decisions come from bytecode and live guards. The source and bytecode
for each comparison stayed identical.

| Whole guest, warm ms | Ibex at `4101e7de` | Both changes | Compiled Bun | Paired time saved vs Ibex, 95% interval |
|---|---:|---:|---:|---:|
| Weighted, M1 Max | 2.348 | 1.066 | 0.657 | 54.7% [54.5, 55.0] |
| Sparse, M1 Max | 1.255 | 0.871 | 0.818 | 30.8% [30.2, 31.3] |
| Weighted, M5 Max | 1.907 | 0.853 | 0.568 | 55.8% [53.5, 57.2] |
| Sparse, M5 Max | 1.075 | 0.833 | 0.838 | 23.6% [12.7, 28.3] |

Each row uses 18 balanced blocks after a primer. Take the median of
passes 9–16 in each fresh process, then the median per build. Compute
savings within each block and bootstrap 5,000 resamples of whole blocks.
Bun `eb769f9e` used `build --compile --aot`. Load varied on both hosts.
Sparse remained 6.1% slower than Bun on the M1. The first M5 interval
against Bun includes zero. A second 18-block M5 run at lower load
measured 0.462 vs 0.432 ms, a paired 8.7% deficit [4.8, 11.0].
Weighted retired 64% fewer instructions on both Macs,
with 3,354,966 fuel. Sparse retired 33% fewer, with 3,295,666 fuel.

**Selection matters.** Allowing the unboxed loop to claim integer reads
made sparse setup faster but raised whole-program instructions by 56%.
It displaced the existing staged traversal. Excluding reads through the
same local, including register copies, preserves that traversal. A separate
counter build recorded 524,288 direct stores on weighted and 449,389 on
sparse. Ten applications and four new library guests recorded zero.
These are improvements to two classes of numeric loops. No application
suite speedup follows from these measurements.

After a completed child, compute the next caller iteration privately.
A miss continues after the completed call. Inside an unfinished child,
resume with its last committed cursor. A 290-call test covers the
256-call bound. Host probes over 82 grants and actions compared saved
registers, output and fuel with interpreter and mixed registration.
The [mixed pause reason](../issues/closed/20261222-preserve-requested-pause-reasons-across-mixed.md)
already differed on the baseline. [LLP 0037.000 §230](0037.000-true-bun-style-aot.rfc.md#230-honor-a-pause-across-a-mixed-call)
restores the requested reason across guest frames.

Separate diagnostics favor the document walkers for further Prettier work.
On the M5, generating the document accounted for 16.44 ms of a 32.01 ms
paired gap to Bun on handlers. By contrast, removing 1.72 million GraphQL
return records after forwarding their fields saved another 0.46% of
process instructions. Guarded early majors reduced Search peak footprint
from 65.03 to 17.94 MB but raised it by 34% on a retained graph. Keep
the collector policy unchanged and investigate the [charge trace](../issues/20261222-audit-transient-charges-entering-major-collection.md)
and [Search fuel change](../issues/20261222-account-for-the-search-fuel-change.md).
The local evidence is in `target/bun-aot-0038.011/`.

## 22. Dependent addresses and Prettier document walks (2026-12-22)

Compare the C11 emitter at `1b36f988` with the same tree plus the
[checked integer changes](0004-aot-native-compilation.rfc.md#indexed-buffer-walks),
[live string comparisons](0004-aot-native-compilation.rfc.md#literal-dispatch)
and [stack operations](0004-aot-native-compilation.rfc.md#named-native-calls).
Bun used `build --compile --aot` at upstream `eb769f9e4`. These are
paired warm guest times on an M5 Max. For each fresh process use the
last eight of 16 numeric calls or ten of 30 formats. Report the
median percentage change within blocks. The two compilers produced
identical bytecode on 19 inputs.

| Guest | Blocks | Before ms | After ms | Bun ms | Paired change vs before |
| --- | ---: | ---: | ---: | ---: | ---: |
| Sparse decay | 24 | 0.466 | 0.378 | 0.428 | −16.45% |
| Weighted find | 24 | 0.552 | 0.482 | 0.371 | −11.55% |
| Drain | 24 | 0.366 | 0.256 | 0.165 | −21.76% |
| Prettier handlers | 18 | 38.45 | 36.29 | 9.24 | −5.96% |

Use the lower-load numeric repeat. The first sparse comparison on a
busy host was inconclusive against the control. Paired 95% bootstrap
intervals versus Bun favored sparse in both runs. In the repeat
sparse took 10.97% less time than Bun [10.43%, 12.35%]. Weighted
and drain still took longer. On an iPhone SE in 12 balanced launches
before UIKit, sparse took 8.35% less time and weighted 18.96% less.
Both preserved Node output and fuel. Check fast commits separately.
One overlap test always fell back. A second recorded 3,759 commits
across all four signed and unsigned word-view pairings under UBSan.

The next address needs only the word just read. Use the full
integer for the bound, signed sentinel and guest result. In a
separate C control with the same visit order and four nodes per
branch, four independent chains reduced 3 MiB random traversal
from 6.707 to 1.872 ns per node at about 5.75 instructions per
node. Exposing those chains required changing the link values.

String leaves matched the tenth label in two document walkers.
They accounted for 74.1% of 24.37 million comparisons in 30
formats. Preserve visitor calls, read each live label in order
and check actual push and pop methods. The combined compiler
retired 7.30% fewer instructions on the unchanged module and
spent 72,816,062 fuel in both arms. A separate driver checked
complete formatted text against Node. Total time improved 5.70%
on handlers, 3.51% on classes and 4.56% on JSX. Document generation
alone on handlers still took 18.12 ms against Bun's 4.90 ms.
The next useful target is the visitor call on a leaf. The local
evidence and replay scripts are in `target/bun-aot-0038.012/`.

## 23. Integer callers and absent fields (2026-12-22)

Compare [indexed buffer walks](0004-aot-native-compilation.rfc.md#indexed-buffer-walks),
[mixed typed reductions](0004-aot-native-compilation.rfc.md#ordered-typed-reductions)
and [early visitor returns](0004-aot-native-compilation.rfc.md#absent-discriminants)
with `0f32e155`. The main tree at `9ee314b2` has the same baseline
emitter. Use the prior release runtime in both arms. The Apple
arm64 Bun executable was built with `build --compile --aot` at
`eb769f9e4`. Each numeric result uses the last eight of 16 calls in
24 paired, order-balanced blocks after one discarded block.
Differences are median within-block percentages.

| Machine and guest | Before ms | After ms | Bun ms | Against before | Against Bun |
| --- | ---: | ---: | ---: | ---: | ---: |
| M1 Max drain | 0.440 | 0.201 | 0.268 | −53.69% | −23.36% |
| M5 Max drain | 0.256 | 0.117 | 0.166 | −54.78% | −29.83% |
| M1 Max weighted | 0.919 | 0.693 | 0.659 | −24.55% | +5.32% |
| M5 Max weighted | 0.478 | 0.383 | 0.371 | −20.56% | +3.46% |

In a separate M1 Max diagnostic, proving only the sum changed drain
by +0.31%, and proving only induction by −4.80%. Together they saved
50.13%. Keeping the previous double loop on a failed seed check
avoided a 261–303% slowdown on fractional, negative and wide seeds.
Misses still retired 7–9% more instructions on the M5 Max. In 12
paired iPhone SE blocks, drain saved 50.49% and weighted saved
25.34%. There was no phone comparison with Bun.

On M5 Max the weighted initialization phase took 67.7 µs against
55.3 µs in Bun. The walk and sum were close at 294.1 and 17.2 µs
against 295.3 and 18.9 µs. Omit the extra masked initialization loop.
It improved weighted by 5.29% on M1 Max and slowed the all-double
control 20.88%. The new loop never ran there. The old loop acquired
more stack traffic. Training Clang on the same guest separately
recovered 6.59% on weighted, with most of the change in initialization.
These compiler comparisons use ordinary unprofiled optimization.

Across 30 formats, four Prettier visitors took the checked return
3,440,516 times. In 18 paired M5 Max blocks the last ten handler
formats improved 3.20% [1.28%, 4.26%] from 36.217 to 35.114 ms.
Process instructions fell 2.95%. A second driver checked every
formatted byte and improved 3.19% on handlers and 2.58% on JSX.
The interval on classes included zero. Moving the guard into three
callers saved only another 0.41% of instructions in a sliced diagnostic.

All 19 bytecode files were identical. Twelve generated C files also
matched exactly. Among the other controls sparse improved 1.36%
on M5 Max. The chain matrix was inconclusive. Palette slowed 0.84%
in 18 blocks. An independent 72-block repeat gave −0.36%
[−1.27%, +1.14%]. Match grant policies when comparing fuel.
[Unlimited RegExp accounting](../issues/closed/20261222-unlimited-regexp-shortcuts-omit-matcher-steps.md)
differed from finite grants on both builds. [LLP 0037.000 §225](0037.000-true-bun-style-aot.rfc.md#225-account-for-completed-scans-across-dispatch-and-compiled-loops)
records the subsequent fix. The local raw data,
diagnostics and checks are in `target/bun-aot-0038.013/`.

## 24. Compact calling convention (2026-12-22)

A React reconciler makes about 750,000 calls per iteration and spends no time in loops worth a special form. There the ordinary code pays for frames: each call publishes a `CallFrame`, widens values to 64 bits in `regs` and reads them back. This convention compiles whole functions again, in one C unit per module, without frames between them.

### 24.1 Values and roots

Values are 32-bit `SmallValue`s in C locals. The closure, the receiver and the first four arguments travel in registers. A value that lives across a call sits in a slot of a root area of the VM (`lean_base` to `lean_end`), allocated at the first entry, which the collector scans and updates up to `lean_sp`. Only slow paths write `lean_sp`. Registers are split into independent values first, so few of them need a slot. `SV_EMPTY` as a result means an exception.

Each function that calls checks the root area and the native stack, of which half stays free for the runtime: it bounds nested entries by count, not by address. A property read checks them before it runs a getter. A frame exists only at the outer entry (`ln_enter`). Calls to natives, other modules and functions that stay in ordinary code go through it.

### 24.2 Property access

Sites that use one object share one shape check until the next call. Each group of sites learns a shape and the offsets of its fields. A static analysis finds where the check still holds. After each call the shape is checked again, and if it has changed, the function goes on in a second copy that assumes nothing. Three or more stores in a row to `this` are written at once when they add the same properties as before.

Sites with several shapes share one table keyed by shape and name. It also holds inherited, absent and getter properties, own properties in the overflow storage, and has one key each for unmodified strings, numbers, arrays, functions and collections. A collection with the prototype of a class has the key that the runtime makes of that prototype. The keys that are array indices are in it too, as numbers. Stores share a second table of this kind. The runtime does not cache `prototype`, `name` and `length` for functions, because some have them without a slot and others inherit them.

What the sites learn is static C data that belongs to the first VM that enters it. Another VM of the process, or the same VM after a realm reset, runs ordinary code. The shared table takes no dictionaries: `delete` changes them without a new shape id, and a major collection can give the id of a dead one to an object with other slots. It takes no built-in iterators either, because they share one shape and have different prototypes.

Sites learn only what a minor collection does not move. In a program that allocates little, its methods would stay in the nursery for good, and each call would look them up again. After 4,096 such reads the next refill of fuel at the start of a function runs one minor collection. A refill later in a function does not, because its values have no roots there. This takes Richards from 23.1 to 6.8 ms per iteration.

A lookup [pays for each block of 64 prototypes](0031.017-stepped-array-traversals.rfc.md#execution-mode). After the first payment the compact shared table takes no more inherited or absent properties.

**Local cache occupancy (24 December 2026).** For a named object read or method call, the interpreter consults its shared table only when all four local entries are occupied. A [cold AOT site](../crates/ibex-vm/src/dispatch_aot_helpers.c) that reused another site's method across 135 prototypes spent 416 ticks instead of 544. Apply the same condition before probing that table.

A [compact shared hit](../crates/ibex-aot/src/lean.h) must also leave the same local entries behind. Use it only when the local cache already knows the shape or is full. Otherwise let the ordinary lookup learn it. Skipping this step on shallow objects made one later sequence of deep reads cost 8,147 ticks instead of 7,891. The [regression](../crates/ibex-aot/tests/aot_fastpaths/compact_calls.rs) fills two sites with the same sequence of shapes, then reads a deep object at both and at a third, cold site. The first and third pay for the walk.

**Which receivers can share a lookup (24 December 2026).** A full site can still owe the walk. For a named read, use the interpreter's [non-ordinary object probe](../crates/ibex-vm/src/dispatch.c) or [primitive probe](../crates/ibex-vm/src/dispatch_fast_w22.c). For a named call, try the local method cache first. On a miss at a full site, the [method probe](../crates/ibex-vm/src/dispatch_method.inc.c) can share a lookup for ordinary objects, strings and eligible arrays. A number, boolean, symbol or function can share a value read under conditions where a method call still pays for the walk.

Fill two sites with six shapes and keep a third cold. Read a field across 135 prototypes at the first, second, third and second sites in order. For strings, arrays, numbers, booleans, symbols and functions, the [former AOT lookup](0037.000-true-bun-style-aot.rfc.md#136-count-common-property-reads-outside-the-loop) charged 670 ticks in a standalone case that cost the interpreter 414. Two extra walks cost 256 ticks. With method calls a string or plain array cost 430 ticks and the other four kinds cost 686. The [linked tests](../crates/ibex-aot/tests/aot_integration/forwarded_calls.rs) also delete the property and exercise failed calls under stepped grants.

SSA code reaches both probes through the [helper table](../crates/ibex-vm/src/jit_rt.rs), so a named call needs a slot of its own. With only the read slot, five calls on a number cost 423 ticks in an `--aot=ssa` build instead of 935. On x86-64 the JIT had the same fault, which its [test](../crates/ibex-ssa/tests/ssa_e2e.rs) covers.

For fixed-length typed arrays, the subclass key depends on the live prototype as described in [LLP 0007.021](0007.021-wave19-callprop-hof-gval-iter-promise.rfc.md) §2.3. The C11 helpers delegate both operations to the corresponding VM probes. The [subclass regression](../crates/ibex-aot/tests/aot_integration/forwarded_calls.rs) warms two sites, then checks a cold call through 135 prototypes, two distinct Uint8Array subclasses, an own getter and a replaced method under collection and short grants.

A call of `push`, `pop`, `at`, `get`, `has`, `call`, `apply` or `charCodeAt` remembers that its receiver had the builtin of that name. Any change of a prototype value moves `proto_epoch`, which ends that.

A read from a proxy takes the steps of the interpreter: resolve the trap, call it like any function, check its result. The runtime alone would run the trap without the charge for a call.

### 24.3 Which functions and modules

Generators and functions that read the frame of their caller stay in ordinary code. So does every run with a fuel limit, a deadline, an interrupt handle or a profiler, or under GC stress, because these need resumable frames or a collection at each allocation. `ln_enter` decides that at run time.

An async function is no exception, because no native frame of it is ever suspended. It makes a closure that holds its state and calls that closure for each step, through drivers of the runtime library that are compact too.

A derived constructor finds its `new.target` in the root slot below its own. Only `new` and `super(...)` start one in compact code, and both put it there. The runtime calls a parent that is not compact and takes the same value. A frame that enters a derived constructor runs its ordinary code, which leaves the rest of the function to the interpreter at `super(...)`.

Ordinary code has the typed graphs of §11 and forms for whole loops over numbers, strings and typed arrays, with which it can be twenty times faster. Everywhere else compact code is faster. Calls between the two are slow, so a module uses one or the other. It stays in ordinary code in three cases:

- A graph holds at least 5% of its functions.
- More than 20% of the instructions in its loops belong to loops with such a form. In a module of fewer than 16 functions one such loop is enough, because it can be all the work.
- Such loops call typed copies of functions, and at least 7% of all instructions are arithmetic or element accesses in loops.

The size of a module tells nothing else. Of 52 programs with 2 to 2,852 functions, measured in both kinds of code, this picks the slower kind for two: fflate, which compact code runs 2.1 times faster, and V8 v7 RegExp, which ordinary code runs 5% faster. The helpers take 90 to 280 KB and up to a second to compile, and executables with compact code are 2 to 46% larger.

A build of selected functions stays in ordinary code too. Many calls would leave the compact code, and its helpers alone can exceed a limit on the size of the code.

`IBEX_AOT_LEAN=0` and `=1` override the choice. `=stress` also keeps the code under GC stress, to test its roots. Executables of `ibex build` never qualify: their host always installs an interrupt handle, and their main turn can pause.

### 24.4 Results and limits

On an M4 Mac the reconciler takes 11.2 ms per iteration instead of 19.5 ms, and server rendering 8.7 ms instead of 9.2 ms (medians of 13 runs). Among the programs of `bench/real-apps.mjs` the rule also picks `graphql-engine` (18.7 ms instead of 23.6 ms for the whole process), `react-dom-ssr` (13.8 instead of 14.3) and `react-reconciler` (17.0 instead of 25.7). At that time the other applications of both sets kept ordinary code and stayed within about 1%. Results and fuel are unchanged. Binaries of these programs grow by 24–28%, because ordinary code stays for the cases above.

One difference remains: recursion goes deeper before the `RangeError`.

### 24.5 Stack traces

Each compact function keeps its closure in the last fixed root slot,
including when no later instruction reads it. Before a call or slow
operation, write the current position in the following slot and place
any temporary roots after that. The position is the instruction offset
in the concatenated function bodies. A separate entry mark from
`ln_enter` names the physical frame. Both marks use reserved immediate
encodings. Collection updates the closure and skips the marks.

Stack capture walks the same published prefix as collection, in reverse.
`Error.captureStackTrace(o, f)` skips through the actual closure `f`,
including inside copied functions (§24.10), where each copy keeps its
closure in its own root slot. Two calls of the same function body can
have different cutoffs. If the closure is absent, no caller is shown.
The regression exercises both orders of two sibling closures and a third
that was never entered.

### 24.6 Arguments, callbacks and text

A function that reads `arguments` or a rest parameter only as a length and as elements gets no array. The caller leaves the values in root slots just below those of the function and passes their number. Any key that is not the index of an argument builds the array after all. `React.createElement` is such a function, called about 15,000 times per iteration in both programs.

`map`, `filter`, `reduce`, `forEach`, `some`, `every` and `find` call a compiled callback directly, for up to 256 elements. The rules for holes, for changes to the array during the loop and for fuel are those of `ibex_try_array_hof_fast`, which takes every other case. Key lists for `for-in` and `Object.keys` come straight from the shape cache of the interpreter.

Appending copies up to 16 bytes with one store whatever the length, because a branch on the length of each piece mispredicts. The buffer of a two-byte string grows in place too. A small integer is formatted into the result. A search in a short one-byte string looks for the first character of the text at eight places at once.

A function with own properties, such as a component with `defaultProps`, has a key made of the shape of those properties.

Together this takes the reconciler from 10.63 to 9.96 ms per iteration and server rendering from 8.60 to 7.84 ms (medians of 15 runs on the same Mac, without other changes).

### 24.7 Numbers and elements

A value that is only used as a number lives in a C `double` from its definition to its uses, so loops over fractions allocate no boxes. A comparison of two such values still tries small integers first. A constant operand of a bitwise operator is part of the code. An element of a typed array or of an array of doubles goes there directly, and a store of such a number does too. The checks are those of the interpreter: a live buffer of a fixed length, an index inside it, and storage that is neither shared nor frozen.

A hole or an index outside an array is `undefined` without a lookup while no prototype has indexed keys.

`Math.min` and `Math.max` of up to three numbers, `Math.pow`, `DataView` reads and writes, `pop`, `sort` and lookups in collections run without a frame. So does arithmetic on booleans, which count as 0 and 1. `sort` moves positions of a snapshot in the root area and keeps the order of comparisons of `ibex_try_array_sort_fast`. Comparisons with a string literal compare its bytes, without the string itself. Iterators over packed arrays, sets and maps step without the runtime, and a loop keeps their place in C variables until its next call. Small numbers find their entry in a collection by the hash of the runtime.

A comparison of two numbers or of two short one-byte strings runs in a function that cannot collect, so the caller writes no roots for it.

Milliseconds per iteration in ordinary code and in compact code with all of §24, the lowest of 15 runs on an M4 Mac that was also busy with other work:

| Program | Ordinary | Compact |
| --- | ---: | ---: |
| React reconciler | 20.3 | 9.8 |
| React server rendering | 9.7 | 7.4 |
| GraphQL | 17.9 | 12.4 |
| Prettier | 43.2 | 37.4 |
| PostCSS linter | 14.1 | 12.0 |
| MessagePack, XML and CSV | 28.9 | 23.6 |

Results and fuel are those of the interpreter.

### 24.8 Known kinds

The compiler infers which kinds of values each name can hold: undefined, null, boolean, object, number, string or anything else. Operations tell the kind of their result, and a call tells it when only one function can be its target and the kinds of what that function returns are known. The search repeats until nothing changes, so recursion and loops are covered. Nothing about properties, elements or arguments is assumed.

A comparison of values that cannot be equal with other bits is one compare. A condition tests only the kinds that can occur. The result of `typeof` that is only compared with names of types stays a number and never becomes a string. A call with one possible target does not look at the function again; builds with `IBEX_AOT_LEAN=stress` check that claim and stop on a mistake.

Reads that miss their site look first in one table of own fields by shape and name, then for a cached absence or a field of a prototype. Natives that need neither a frame nor wide values have their own table. They include `Object.is`, `Object.hasOwn`, `hasOwnProperty`, `Array.isArray`, `Math.clz32`, `push` and bound functions.

This executes 7.6% fewer instructions in server rendering and takes the reconciler from 9.94 to 9.46 ms per iteration and server rendering from 7.62 to 7.27 ms (lowest of 15 interleaved runs on the same Mac, which was busy with other work).

Two larger ideas were measured with edited C and are not worth building. Keeping every root slot in a register, with collection switched off, saves only 2% in server rendering and 3% in the reconciler. Knowing the layouts of objects at build time saves at most 3%.

Three more were built, measured and left out. A guess of the slot of each property at build time changes the times of seven applications by between −1.9 and 1.2%, with executables up to 1.2% larger. Passing captured variables that never change by value avoids up to 28% of the reads of cells and saves no time. A second copy of every function, which leaves for the first one where a guess fails, shows no gain above the noise of 3% in the reconciler and in server rendering, with executables a fifth larger and 2.5 times the compile time. Such a copy pays only where numbers stay plain (§24.11).

### 24.9 Builtin methods

A call of a method with the name of a builtin, such as `push`, `get`, `charCodeAt` or `Math.floor`, first tries a short form of that builtin in C. A form belongs to a name, a number of arguments and a kind of receiver. It runs once a lookup of that name on such a receiver has found the builtin, and not through a getter, until any prototype value changes (§24.2). Forms call nothing, collect nothing and throw nothing. They decline for lists and texts so long that the runtime charges for them. When a form declines, nothing has happened, and the call goes on as usual. Most other builtins are called as C functions, without a frame.

### 24.10 Copied functions

A call that most likely has one target gets a copy of the target in its place, if that has at most 24 instructions, no loop and no handler (up to 48 when it mostly computes, and 60 — including loops — for a private function with a single module-wide call site). Copies nest up to four deep; a function takes no more past 1,500 instructions. The target is a guess from how closures, variables and properties are made. The copy starts with a test of the callee, or of the method of the receiver, and the call stays behind it for everything else. Instructions of a copy keep their positions, so stack traces show its function.

### 24.11 Loops over plain numbers

A loop of up to 240 instructions that computes or that reads elements, lengths or characters has a second copy. Its numbers are C integers of a known range or doubles, and a list is an address, a length and a type. The first jump back enters the copy, because most loops that a program comes to are over before it. An instruction that meets anything else goes on at the same place of the first loop. A copy that is left within four rounds waits twice as long before the next try, up to 1,024 rounds.

The range of a result follows from those of its operands, and only one that can leave the range of its type has a test. What an index is made of stays whole, so `n * i + j` is integer arithmetic. The bytecode of a `for...of` loop starts the index only after the test for a plain array. Compiled code starts it before, so that it is a number on both paths.

A list is an array, a string or a typed array whose buffer cannot change its length. What the loop knows of it ends with each call and with each write that can change it, and the next read looks again.

The kind of a typed array is a guess. The compiler follows constructors, `from`, `of` and methods such as `subarray` through variables, properties, parameters and results, like targets in §24.10, but ignores writes that it does not understand, and the first of two kinds stays. The copy asks for the kind once and keeps a second length, which is zero for any other list. The test of an index against it is the only one before an element. A wrong guess costs one call for each element. A loop with such arrays can have 960 instructions.

A function of up to 240 instructions, of which a third computes, is a copy as a whole. It starts on plain numbers when its arguments are numbers, and only its result becomes a value again. Calls of `Math` functions count as computing, also of those that a variable holds. Each compares its function with the builtin.

On an M4 Mac (lowest quarter of 7 to 12 interleaved runs) an index for text search takes 22.9 ms per iteration instead of 31.8 ms since copies start at a jump back and look at lists only before a read. Whole indices, characters and the places of iterators (§24.7) bring it to 18.4 ms. Numeric functions, their larger copies and the kinds of typed arrays take a program with a Delaunay triangulation and an R-tree from 17.4 to 6.3 ms.

### 24.12 Direct constructors, module getters, and fast paths

`new F(...)` calls a compiled constructor directly through a per-site `LCtor` cache that remembers the prototype and initial shape of `F`, allocating and zeroing the inline slots in the nursery without entering the runtime. Own module-export getters that only read a fixed slot from a settled object or variable cell are cached in 64-byte-aligned `LAway` entries and resolved directly without invoking a getter frame while preserving exact fuel charges.

Overflow property reads (`LN_FAR`) stay inline via `ln_ov_cell`. Write barriers are elided on `PutOwnBySlot` and `SetClosureUpval` for objects and closures freshly allocated in the same basic block with no intervening collection.

`ln_small` and `ln_int` pack doubles and 32-bit integers directly (using `fjcvtzs` on AArch64) without round-tripping through 64-bit NaN-boxed values. Bitwise masking with constants (`ln_mask`) stays on tagged small integers directly and moves boxed-double handling out of line. Short forms cover `Array.prototype.join` (with exact loop-fuel charging above 1,024 elements) and `String.prototype.localeCompare`. Non-escaping `for-in` and `Object.keys` arrays track the source shape (`ln_flat_shape`) so property reads and `hasOwnProperty` checks hit inline slots directly. Stack-trace mark stores (`LN_PUT_MARK`) prevent the C compiler from hoisting constant-pool loads out of hot loops.

### 24.13 One way through a call

When a call passes known constants or a fresh object literal to a small compiled target, `lean_known.rs` specializes a single straight-line path through the callee up to a bounded step limit. Fresh object literals consumed only by the specialized path stay in registers and are materialized only if a runtime guard falls back to the general call. Literal property-name tables are deduplicated per function.

### 24.14 Planned offsets

`lean_layouts.rs` collects property names from object literals and constructor `this` stores across the module to predict the inline slot order of grouped objects with at least three fields when every matching layout agrees with no conflicting layout in the module. Each planned group checks a single `LFront.exact` shape header (`LN_EXACT_HIT`) and reads or writes its predicted slots at constant offsets; mismatches fall back to `ln_planned`, which caches the primary or secondary non-exact `LView` in `LGroup.first` with a precomputed `LView.marked` pointer. A forward may-be-checked analysis (`Fact::May`) lets subsequent accesses skip redundant header reloads when an earlier path already verified the shape. In copied loops (`lean_loops.rs`), planned groups whose intervening operations are pure or bail to the original loop on slow paths (`Loop::exact`) drop all per-access `LN_EXACT` checks and fallback blocks inside the loop body.

### 24.15 Tables of cases

Chains of strict-equality and ordered comparisons against small integer constants targeting distinct blocks are recognized by `lean_switch.rs` and emitted as C `switch` statements so the backend can lower them to jump tables or binary trees.
