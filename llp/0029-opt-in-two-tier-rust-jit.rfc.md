# LLP 0029: Shared Speculative CFG-SSA Compiler (`ibex-ssa`) with Dual Drivers (Build-Time AOT `.o` & Opt-In Runtime JIT)

**Type:** RFC
**Status:** Proposed (Pre-Implementation Spec — revised after two 5-seat/4-family blind panel passes by Neon, Fable, Astra, Opus, and Grok + Linux `x86_64` Phase-0 attribution & Step-0 zero-JIT wins on `feat/llp-0029-ssa-jit`; `rules/RULES.md` and `rules/NOT-DOING.md` remain unchanged until Step 1's dual-driver vertical-slice benchmark gate reports back)
**Systems:** VM, JIT, AOT, Heap, Bytecode, Verification, Standalone CLI
**Author:** Charlie Cheever
**Implementer:** Charlie Cheever / Antigravity
**Date:** 2026-12-11
**Revised:** 2026-12-11 (Pass 2 panel synthesis + Step 0 landing: unified both forks behind ONE pure-Rust Speculative CFG-SSA compiler core `crates/ibex-ssa` driving two thin backends — Arm A build-time `.o` + offline `.pgo` and Arm B opt-in runtime W^X JIT — so both are benchmarked head-to-head on identical IR/passes before ratifying any `RULES.md`/`NOT-DOING.md` amendment; replaced `fp->regs[bc_num_regs..]` spills with a dedicated VM-owned `jit_root_stack` scanned by `VmRoots::visit_roots`; defined an explicit `ibex_jit_deopt_to_interp` trampoline + entry-fuel leaf contract; moved JIT entry slots onto `LoadedModule` with cross-slab revocable dispatch and `jit_depth == 0` slab retirement; hardened `proto_mutation_epoch` vs. moving `Pic4` holder reloads; raised IR unit cap to `>= 16 KiB` bytecode / `8k–16k` IR nodes to cover measured hot functions like `nextToken` (`3,762 B`); strict `#[cfg(feature = "jit")]` / `#ifdef IBEX_JIT` `0 B` gating; split Stage B into `1B-1` core speculative SSA + `1B-2` allocation sinking with async Lean 4 + Z3 proofs; committed `bench/attribution.mjs` and folded in Step-0 `Math.imul` + pure-C `new Promise`/pending-adoption wins.)
**Related:** LLP 0000, LLP 0001, LLP 0002, LLP 0004, LLP 0005.002, LLP 0015, LLP 0023, LLP 0024, LLP 0026, LLP 0027, LLP 0028

---

## 1. Motivation & Reproducible Attribution (`bench/attribution.mjs`)

`ibex3` already sweeps pinned Hermes **21/21** and beats **Bun AOT (`bun build --compile`)** on binary size (`2.1–4.1 MiB` vs. `59.4 MiB`), cold start (`1.5×–2.0×` faster), streaming & multi-tab RAM (`2×–6.7×` lower), `.ibx.ts` compute kernels (`1.73×–22×`), and full coding-agent `S3` turns (`133.9 ms` vs. Bun's `134.2–150.0 ms`, `LLP 0026`).

Reproducible Linux `x86_64` attribution (`node bench/attribution.mjs --samples 5 --bun --aot --real-apps`, AMD EPYC 9454, `Bun 1.4.5`, post-Step-0 zero-JIT `Math.imul` + pure-C `Promise` fast paths):

| Workload | `ibex3` interp *(post-Step 0)* | `full+PGO` AOT *(Clang `-O3`)* | **Bun 1.4.5** | Gap (`interp / bun`) | **JS % vs. Native %** *(time-weighted)* |
|---|---:|---:|---:|---:|---:|
| `spatial-delaunay-rbush` | 67 ms | 50 ms *(25.4s)* | **18 ms** | **3.72×** | **99.4% JS** / 0.6% Nat |
| `search-etl-minisearch` | 112 ms | 95 ms *(21.4s)* | **36 ms** | **3.11×** | **96.7% JS** / 3.3% Nat |
| `css-linter-postcss` | 49 ms | 56 ms *(19.1s, regressed)* | **19 ms** | **2.58×** | **95.1% JS** / 4.9% Nat |
| `prettier-format-js` | 185 ms | *(regresses, LLP 0024)* | **89 ms** | **2.08×** | **95.7% JS** / 4.3% Nat |
| `protocols-msgpack-xml-csv` | 85 ms | 84 ms *(auto@128)* | **34 ms** | **2.50×** | **97.1% JS** / 2.9% Nat |
| `graphql-engine` | 72 ms | *(regresses, LLP 0024)* | **43 ms** | **1.67×** | **92.9% JS** / 7.1% Nat |
| `react-dom-ssr` | 62 ms | — | **27 ms** | **2.30×** | **91.5% JS** / 8.5% Nat |
| `react-tsx-native` | 21 ms | 21 ms *(auto@128)* | **12 ms** | **1.75×** | **88.2% JS** / 11.8% Nat |
| `edge-api-hono` | 10 ms | 10 ms *(auto@128)* | **8 ms** | **1.25×** | 77.3% JS / 22.7% Nat |
| `async-sse-pipeline` | **20 ms** *(was 23 ms)* | 20 ms | **5–6 ms** | **3.3–4.0×** | **90.3% JS** / 9.7% Nat *(was 33.5% Nat!)* |
| **10-App TOTAL** | **683 ms** | — | **291 ms** | **2.35×** | **~94% JS / ~6% Nat** |
| **`j4-schema`** *(10k records)* | 9 ms inner / **14.7 ms wall** | 8 ms / 12.4 ms | **4 ms inner** / 73.4 ms wall | **2.25×** *(exec)* | **99.9% JS** / 0.1% Nat |
| **`S2a-CPU`** (`asm + md`) | **65 ms** *(was 74 ms)* | **64 ms** *(15.8s)* | **19 ms** | **3.42×** | **78% JS** / 22% Nat (`JSON` ~8 ms vs 5 ms) |
| **`mixHash_25k`** *(micro)* | **16 ms** *(was 20 ms)* | **14 ms** *(was 16 ms)* | **2 ms** | **8.0×** | 100% JS (`charCodeAt` + `Math.imul`) |

Step-0 zero-JIT wins (`dispatch*.c` / `emit_call.rs` / `promise.rs`, iOS-safe) already eliminated `18,332` of `18,334` `ibex_slow_construct` calls on `async-sse-pipeline` (`Promise [native]` dropped `25% → 0.1%` CPU, `23 → 20 ms`, shifting `async-sse-pipeline` itself to **90.3% JS** in `<async_fulfilled>`/`<async_step>`/`parseSse`/`makeSsePayload`) and cut `mixHash_25k` (`20 → 16 ms`) and `S2a` (`74 → 65 ms`). Rope strings are explicitly deferred to a separate RFC because `str_raw_view` is CBMC-verified across `dispatch*.c`.

Three empirical facts bind the architecture:
1. **9 of 10 real apps (~94% of 10-app CPU) and `j4-schema` (99.9%) are overwhelmingly pure JS execution — NOT native builtins or GC.**
2. **Bytecode dispatch is only ~10–20% of the Bun gap.** Full Clang `-O3` AOT eliminates 100% of dispatch yet still runs `S2a-CPU` `64 vs 19 ms`, `mixHash_25k` `14 vs 2 ms`, `highlightCodeLine` `33 vs 12 ms`, `j4-schema` `8 vs 4 ms`, `spatial-delaunay-rbush` `50 vs 18 ms`, and regresses `css-linter-postcss` `49 → 56 ms` (`nextToken` bloats to `534 KiB` of C).
3. **~60–75% of the gap requires speculative CFG-SSA optimization:** cross-block `f64`/`i32` unboxing + loop-hoisted string/array/TypedArray/PIC guards, speculative leaf/intrinsic inlining (`charCodeAt`, `Math.imul`, `vNum`/`vStr`/`vBool`, `_link`, `inCircle`), compact `farcode` cold-exit outlining so large functions stay L1i-resident, and (in `1B-2`) allocation sinking for non-escaping objects/strings.

---

## 2. Core Architecture: ONE Shared `crates/ibex-ssa` Core, Two Thin Drivers

To resolve the Pass 2 panel's strategic fork (*build-time speculative `.o` + offline PGO* vs. *opt-in runtime W^X JIT*) with **measurements instead of guesswork**, we build **one pure-Rust, zero-third-party-dependency Speculative CFG-SSA compiler core (`crates/ibex-ssa`)** directly above `dispatch.c` (no standalone Tier-1 baseline JIT, no Sea-of-Nodes, no tracing JIT, no runtime LLVM/Cranelift), paired with **two thin output drivers** sharing 100% of `hir`, `rules`, `prove`, `opt`, `sink`, `lir`, `arch/x86_64`, `deopt`, `check`, and Lean 4/Z3 proofs:

```
.ibc bytecode + FeedbackSnapshot (from offline .pgo OR live VM Pic4/callee counters)
      │
      ▼
crates/ibex-ssa  (shared pure-Rust CFG-SSA core: ~95% of code)
  hir → build → rules → prove → opt → [sink] → lir → check → arch/{x86_64,aarch64}
      │                                           │
      ▼                                           ▼
Arm A: Build-Time AOT .o Driver (~400 LOC)   Arm B: Opt-In Runtime W^X JIT (~1.2k LOC)
  - Direct ELF/Mach-O .o writer (no Clang!)    - #[cfg(feature = "jit")] / #ifdef IBEX_JIT
  - Zero W^X, 0 ms warmup, iOS-legal           - 0 B in default/Exact3/iOS builds
  - Consumes offline .pgo (LLP 0023)           - Zero training run; live Pic4/callee feedback
  - Guard fail -> ibex_jit_deopt_to_interp     - Re-specializes dynamic/polymorphic shapes
```

**Why dual drivers first:**
- **Arm A (Build-Time `.o` + PGO)** preserves `rules/RULES.md:58`, works on iOS, has 0 ms warmup on `6–185 ms` CLIs, cuts AOT build time from `19–25 s` Clang down to `< 100 ms`, and fixes `css-linter-postcss`'s `534 KiB` C bloat via `farcode` outlining — **and** can replace `crates/ibex-aot`'s JS C11 transpiler (keeping `.ibx.ts` Clang leaves).
- **Arm B (Opt-In Runtime W^X JIT)** needs zero PGO training run, adapts to dynamic unseen inputs/shapes, and runs on arbitrary `--eval`/REPL/dynamic workloads (adding `~350–650 KiB` only when `--features jit` is enabled; `0 B` on iOS/Exact3).
- **Step 1 empirical gate (before editing `RULES.md` or `NOT-DOING.md`):** Build the narrow vertical slice of `crates/ibex-ssa` + **both** drivers on `x86_64`, benchmark **Arm A** vs. **Arm B** vs. `dispatch.c` vs. `ibex-aot` vs. `Bun 1.4.5` across `mixHash`, `highlightCodeLine`, `j4-schema`, `spatial-delaunay-rbush`, and `css-linter-postcss`, and **only then** ratify the exact scope trade (`Arm A only`, `Arm B only`, or `both`) in `rules/NOT-DOING.md` and (only if Arm B earns a material real-app win over Arm A) a ≤ 20-word clarification in `rules/RULES.md` (keeping `RULES.md <= 700` words; currently `665/700`).

---

## 3. Hardened Architectural Invariants (All Pass-1 & Pass-2 Mechanical Fixes)

Every codebase-verified mechanical bug caught across both 5-seat panel passes is fixed structurally before writing `ibex-ssa`:

### 3.1 Dedicated VM-Owned `jit_root_stack` (Never Extending `fp->regs[bc_num_regs..]`)
- **Why extending `fp->regs` is illegal:** `vm_exec.rs:211-224` stores excess `argc` rest arguments in `fp->regs[bc_num_regs..argc]` (`OP_NEW_REST_ARRAY`, `CallSuperForward`), and `ibex_try_push_setter_frame` (`dispatch_fast_w18.c:63,87`) assumes `fp->num_regs <= 254` and writes ignored setter returns to `regs[fp->num_regs]`.
- **Invariant:** Leave `CallFrame::num_regs` and `fp->regs[0..max(bc_num_regs, argc)]` **100% untouched** (exact bytecode contract). Add a separate VM-owned contiguous **`jit_root_stack: Box<[Value]>`** (`VmRoots`) with a watermark pointer `vm->jit_root_sp: *mut u64` / `vm->jit_root_end: *mut u64` (inside `#[cfg(feature = "jit")]` or shared AOT/SSA runtime).
  - Each SSA-compiled function saves `prev_root_sp`, bumps `vm->jit_root_sp` by `ssa_tagged_spills` slots (zero/undef-initialized), keeps all live GC-traced temporary spills in `[prev_root_sp .. jit_root_sp]` across any GC-capable call, and restores `vm->jit_root_sp = prev_root_sp` on every return/deopt/throw exit.
  - `VmRoots::visit_roots` scans `jit_root_stack[..active_len]` alongside `reg_stack` — **zero native-stack GC walker**, zero collision with `argc`/`OP_NEW_REST_ARRAY`/`ibex_try_push_setter_frame`.
  - Unboxed non-pointers (`i32`, `f64`, loop indices) live in hardware registers or native OS stack spill slots across non-allocating regions. **No raw `cage_base + off` or EPT data pointer may survive any GC-capable call.**

### 3.2 Explicit Deopt Trampoline, OSR Entry, Leaf-Entry Fuel, & `jit_depth` Fallback
- **Single deopt contract (`ibex_jit_deopt_to_interp`):** Every mid-function guard failure (in both Arm A `.o` and Arm B JIT) jumps to a `farcode` stub that:
  1. Materializes any live bytecode registers (`fp->regs[r]`) and sunk allocations (handling OOM cleanly as `DISPATCH_OOM` without corrupting pause state);
  2. Restores `vm->jit_root_sp`;
  3. Tail-calls **`ibex_jit_deopt_to_interp(vm, fp, deopt_ip, out_ret)`** (mirroring `ibex_aot_dispatch_interpreted`, setting `entry_fp = fp`, entering `ibex_dispatch_enter` at `deopt_ip`, and returning `DISPATCH_OK | DISPATCH_THROW | DISPATCH_BUDGET | DISPATCH_OOM` identically to any `IbexAotFn` caller).
  - Because `ibex_jit_deopt_to_interp` completes the current frame to its `OP_RET`/`OP_THROW`/`DISPATCH_BUDGET` exit, `C → SSA`, `SSA → SSA`, and `DISPATCH_BUDGET` pause/resume compose with **zero** caller awareness.
- **Leaf inlining & exact fuel contract:** Even straight-line JS leaf functions decrement fuel on entry (`dispatch.c:1047`) and can pause on `--step-fuel`. Every speculatively inlined leaf callee therefore emits the exact `--budget` check at the inlined call site and **deopts to `deopt_ip` right before the call** if `budget == 0` (preserving bit-identical `fuel_spent()` and `--step-fuel` pause PCs with zero synthetic frames). Non-leaf calls always push a canonical `CallFrame` on `frames[]`.
- **Safe recursion fallback:** Cap native recursion at `vm->jit_depth < 256` to bound OS stack usage; at `256`, fall back transparently to stackless `dispatch.c` (never throwing early before `DEFAULT_MAX_FRAMES = 4,096`).
- **Explicit OSR & hotness (Arm B):** Add a per-function `u16` hotness counter on `LoadedModule` (gated behind `#[cfg(feature = "jit")]`) decremented on entry and loop backedges (never piggybacking on `DEFAULT_FUEL_SLICE = 16,384`). OSR enters a compiled loop header via an explicit `ibex_jit_osr_enter(vm, fp, entry_pc, out_ret)` call that completes the frame.

### 3.3 Module-Owned Dispatch Slots, Cross-Slab Safety & `jit_depth == 0` Retirement
- **Module-owned JIT table (fixing multi-module `fn_id` aliasing & `RealmTemplate` reset):** `fn_id` is module-local, `modules_rt.rs:217` switches `vm->funcs` on `activate_module`, and `realm_template_reset.rs:174` truncates appended modules while copying `'static` `FuncExecMeta::aot_fn`.
  - Store JIT entry pointers per module in **`LoadedModule::jit_fns: Box<[Option<IbexJitFn>]>`** and bind `vm->jit_fns` inside `activate_module` alongside `vm->funcs`.
  - Cross-function calls inside compiled code load through `vm->jit_fns[callee_fn_id]` (or stay within the same compiled unit); no raw cross-slab direct-call address may bypass revocation.
  - `reset_from_template` clears `jit_fns` whenever `ShapeTable::generation` changes or modules are discarded.
- **Immutable RX pages & safe slab retirement:** Once an executable `hot`+`farcode` slab flips `RW → RX` (Linux batched `>= 64 KiB` `mprotect`; macOS `MAP_JIT` + `pthread_jit_write_protect_np`), **its machine code is never patched**. Invalidating a function writes `None` to `LoadedModule::jit_fns[fn_id]`. Retired slabs sit on `JitEngine::retired_slabs` and are `munmap`ped **strictly when `vm->jit_depth == 0` and `vm.roots.active_frames == 0`** (zero live native return addresses on the OS stack). Code budget (default `8 MiB`) is charged to `Heap::aux_bytes`.

### 3.4 Epoch Split & Moving `Pic4` Prototype-Holder Soundness
- **Split `proto_mutation_epoch` from GC `proto_epoch`:** `vm.rs:951-970` bumps `proto_epoch` on every major GC (and minor GC with nursery PIC holders) because `PicEntry::aux_u32` stores untraced cage offsets.
  - Add `ShapeTable::proto_mutation_epoch: u32` (mirrored into `VmState`), bumped **strictly** on prototype/global structural mutations (never on GC), plus `ShapeTable::generation: u64` bumped on `rewind_to` / `sweep_dead_dict_shapes`.
  - Store `expected_proto_epoch` in a per-function data word (never baked globally across all slabs) so a mutation invalidates only functions that actually depend on a prototype assumption.
  - **No untraced moving prototype holders in code:** Own-slot `GetById`/`PutById` guards check `obj.shape_id == expected_shape` (immutable across GC for non-dict shapes). Prototype-chain lookups either check `vm->proto_epoch` against the live `Pic4` entry, walk `obj.proto` (`1–2` loads, GC-safe!), or load the holder from a GC-traced `VmRoots::jit_handles` slot. Never bake raw `HeapPtr32` cage offsets or `Shape::is_dict` IDs into compiled code.

### 3.5 Realistic Compilation Cap & Strict `0 B` Feature Gate
- **IR unit cap sized to measured hot functions:** Real hot functions exceed 512 IR nodes (`nextToken` is `3,762 B` `.ibc` / 67 regs; `Delaunator.update` `1,953 B`; `orient2dadapt` `1,353 B`; `validateSchema` `1,269 B`; `executeQuerySpec` `1,044 B`). Cap single compilation units at **`16 KiB` bytecode / `16,384` HIR nodes** (with synchronous compile time `< 2 ms` per unit and graceful fallback to `dispatch.c` above the cap).
- **Zero-overhead default/iOS gate:** All runtime JIT VM fields, hooks, and C branches are strictly behind **`#[cfg(feature = "jit")]` / `#ifdef IBEX_JIT`**, guaranteeing **literal `0 B` binary delta and `0` branch instructions** on iOS / Exact3 / default hardened builds.

---

## 4. Compiler Structure (`crates/ibex-ssa`, ≤ 1,500 Lines/File)

```
crates/ibex-ssa/src/
  lib.rs              # CompileUnit, FeedbackSnapshot, CompileConfig, pass pipeline
  abi.rs              # VmState/CallFrame/cell layout constants (locked by c_abi_parity)
  hir.rs              # Flat CFG + block-parameter SSA HIR + 16B Type + AbstractHeap Effect
  build.rs            # .ibc + FeedbackSnapshot -> HIR (Braun SSA + leaf inlining)
  rules.rs            # Declarative rewrite rules (NaN-box cancel, const fold, i32 narrow)
  prove.rs            # Go-style dominator-tree factsTable + Poset (tag/shape/bounds elim)
  opt.rs              # GVN, load/store fwd, effect-guided LICM (hoisted string/array/PIC guards)
  sink.rs             # Phase 1B-2: LuaJIT-style allocation sinking & nursery bump folding
  lir.rs              # Low-level IR + forward regalloc + parcopy + jit_root_stack spill slots
  check.rs            # Post-RA symbolic verifier (SSA flow, GC root safety, deopt coverage)
  deopt.rs            # Compact varint deopt descriptors + farcode materializer
  arch/
    mod.rs            # Assembler trait, Label, Reloc, hot + farcode buffers
    x86_64.rs         # Direct x86-64 encoder (~1.2–1.4k LOC) — Step 1
    aarch64.rs        # Direct ARM64 encoder (~1.0–1.3k LOC) — Phase 2
  driver_obj.rs       # Arm A: minimal ELF64 / Mach-O .o writer (~400 LOC, zero Clang)
  driver_jit.rs       # Arm B: #[cfg(feature = "jit")] W^X slab manager & hotness policy
```

**Narrow hot-core boundary:** Inline in HIR→LIR only the ~15 measured hot operations (NaN-boxed & unboxed `f64`/`i32` arithmetic/bitwise/compare/branch, `Pic4` own-slot `GetById`/`PutById`, hoisted `String` `.length`/`charCodeAt`/inline byte load, hoisted `PackedDouble`/`PackedValues`/`TypedArray` `GetByVal`/`PutByVal`, `Math.imul`/`Math.floor`/unary `Math.*`, nursery bump `NewObjectWithBuffer`/`NewArray`/`NewClosure`, direct/leaf calls). Cold operations (`MegaGet`, `Proxy`, `RegExp`, `Date`, `BigInt`, `ForIn`, polymorphic misses) call existing `dispatch_aot_helpers.c` / `slow.rs` through `vm->jit_helpers[id]` in `farcode`.

---

## 5. Verification Along the Way (Honest TCB + Continuous Formal/Symbolic Checks)

- **Honest `TCB.md` boundary:** Emitted native code (both Arm A `.o` and Arm B `--features jit`) is explicitly **OUTSIDE** `TCB.md`'s formally verified `T1b`/`T3` boundary (matching `ibex-aot` at `TCB.md:16`). Default verified & `ibex-agent` hardened profiles compile with `--features jit` off (`0 B` linked).
- **Zero 6th blocking check:** `rules/RULES.md`'s 5 blocking checks (`build`, `test`, `lint`, `caps`, `ref-check`) remain untouched; formal proofs run asynchronously via `./scripts/verify-proofs.sh`.
- **Built-in at every stage:**
  1. **Step 1 / Stage A:** Compile-time `c_abi_parity.rs` layout locks (`VmState`, `CallFrame`, `CellHeader`, `jit_root_stack`, `jit_helpers`); always-on debug/CI **post-RA symbolic verifier (`check.rs`)** checking SSA flow, zero unrooted `HeapPtr32`/derived pointers across GC safepoints, full deopt register coverage, and `hot`/`farcode` branch bounds; **`-d=clobberdead`** dead-root poisoning; `IBEX_GC_STRESS=1`; `--step-fuel` exact parity; **`JIT-Picking`** differential fuzzer vs. `dispatch.c` + `CoreIsa.lean`.
  2. **Stage `1B-1`:** **Z3 (`QF_FPBV`/`QF_BV`)** + **Lean 4.34.1** (`formal/IbexFormal/JitOpt.lean`, `0 sorry`, standard axioms) proving every declarative NaN-box/`i32`/algebraic rewrite rule in `rules.rs` and every `Type`/`IntRange`/`AbstractHeap` lattice transfer function in `prove.rs`/`opt.rs` as each pass lands; Go-style `IBEX_SSA_HASH` auto-bisector and post-pass `check_hir()`.
  3. **Stage `1B-2` & Async Meta-Theory:** `sink.rs` escape/materialization invariants checked by `check.rs` + `IBEX_GC_STRESS=1`; Lean 4 extensions to `Gc.lean` (`jit_root_stack` Cheney reachability) and `ShapePic.lean` (`proto_mutation_epoch` deopt soundness) developed asynchronously without blocking implementation milestones.

---

## 6. Execution Plan & Decision Gates

### Step 0 — Zero-JIT iOS-Friendly Wins & Committed Attribution (Landed on `feat/llp-0029-ssa-jit`)
- Inline `Math.imul` fast path across `dispatch.c`, `dispatch_shared.inc.c`, `dispatch_fast_inline.h`, `ibex-aot/emit_call.rs` (`mixHash_25k` `20 → 16 ms`, `S2a` `74 → 65 ms`).
- Pure-C `new Promise(executor)` trampoline (`ibex_try_construct_promise_fast` in `dispatch_fast_w21.c`) + pure-C pending-Promise adoption in `ibex_try_bound_promise_resolve_fast` (`async-sse-pipeline` `slow_construct` `18,334 → 2`, `Promise [native]` `25% → 0.1%`, `23 → 20 ms`).
- Committed reproducible attribution suite at `bench/attribution.mjs`.

### Step 1 — Dual-Driver Narrow Vertical Slice & Empirical Fork Decision (`x86_64`)
- Implement the prerequisite VM hooks (`proto_mutation_epoch`, `jit_root_stack`, `ibex_jit_deopt_to_interp`, `LoadedModule::jit_fns` behind `#[cfg(feature = "jit")]`).
- Build the narrow `crates/ibex-ssa` vertical slice supporting the hot opcode core (cleanly refusing unsupported opcodes back to `dispatch.c`), with `check.rs`, `-d=clobberdead`, `IBEX_GC_STRESS=1`, `--step-fuel`, and **both** Arm A (`driver_obj.rs` ELF `.o` + `.pgo`) and Arm B (`driver_jit.rs` Linux `mprotect` W^X).
- **Decision Gate:** Interleaved A/B benchmark (`N >= 5`) on `mixHash`, `highlightCodeLine`, `j4-schema`, `spatial-delaunay-rbush`, and `css-linter-postcss` comparing `dispatch.c`, `ibex-aot`, **Arm A (`.o` + PGO)**, **Arm B (Runtime JIT)**, and **Bun 1.4.5** on cold wall time, warm exec, compile time, RSS, and binary size. Use that data to ratify the final scope amendment to `rules/NOT-DOING.md` (and `rules/RULES.md` only if Arm B proves material real-app value over Arm A).

### Phase 1B-1 — Core Speculative SSA Passes + Z3/Lean Proofs (`x86_64`)
- Full `.ibc` lowering (hot core inline + cold ops via `farcode`), `rules.rs`, `prove.rs`, `opt.rs` (unboxing, guard hoisting, GVN), and leaf/intrinsic inlining, with Z3/Lean 4 proofs for `rules.rs` + `prove.rs`.
- **Gate:** 100% conformance (`73/73`), `test262-core` (`107/107`), `real-libs` (`5/5`), 10/10 real apps exact output parity, `IBEX_GC_STRESS=1`, `-d=clobberdead`, `--step-fuel`, `JIT-Picking` (`0` divergences), binary delta `<= 700 KiB`, and real-app speedup targets (`spatial-delaunay-rbush <= 25 ms`, `css-linter-postcss <= 25 ms`, `search-etl-minisearch <= 48 ms`, `S2a-CPU <= 30 ms`, `mixHash_25k <= 5 ms`).

### Phase 1B-2 — Allocation Sinking (`sink.rs`)
- LuaJIT-style allocation sinking & nursery bump folding targeting `j4-schema <= 2.0 ms` and non-escaping object/string temps in `S2a` and real apps, plus full 10-app total `<= 360 ms` (vs. `683 ms` interp / `291 ms` Bun).

### Phase 2 — `aarch64` Backend (`arch/aarch64.rs` + Mach-O `.o` / Apple Silicon `MAP_JIT`)
- Port the isolated `~1.2k LOC` ARM64 encoder reusing 100% of `hir`/`opt`/`lir`/`check`/proofs, validate on `darwin/arm64` against `LLP 0024`/`0026` scorecards, and evaluate retiring `crates/ibex-aot`'s JS C11 transpiler (retaining `.ibx.ts` Clang leaves).
