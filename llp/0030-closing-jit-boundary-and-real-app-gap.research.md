# LLP 0030: Closing the Remaining JIT-Boundary & Real-App Runtime Gap to Bun

**Type:** Research
**Status:** Active (2026-12-11; empirical diagnosis on `jit` branch `HEAD` `e5c239e` + synthesized 5-seat / 4-family blind panel brainstorm by Neon, Fable, Astra, Opus, and Grok; decomposed into sub-RFCs `LLP 0030.000`–`0030.004`)
**Systems:** JIT (`crates/ibex-ssa`), VM (`crates/ibex-vm`), Bytecode (`crates/ibex-compile`)
**Author:** Charlie Cheever / Antigravity
**Implementer:** Charlie Cheever / Antigravity
**Date:** 2026-12-11
**Related:** LLP 0000, LLP 0001, LLP 0004, LLP 0007.027, LLP 0023, LLP 0024, LLP 0026, LLP 0028, LLP 0029, LLP 0030.000, LLP 0030.001, LLP 0030.002, LLP 0030.003, LLP 0030.004

---

## 1. Question & Context

After landing Waves 1–19b of the opt-in pure-Rust Speculative CFG-SSA JIT (`LLP 0029`, `crates/ibex-ssa/`) and Waves 1–25b of the pure-C/Rust VM fast paths (`crates/ibex-vm/`), `ibex3 --jit` has cut the 10 real-world app total from **683 ms** (post-Step-0 interpreter) down to **564 ms** (`e5c239e`) — beating **Node 24** on total wall time (**648.2 ms** vs **749.8 ms**) and already slashing numeric/search workloads (`spatial-delaunay-rbush` **66 → 42 ms**, `search-etl-minisearch` **105 → 71 ms**, `protocols-msgpack-xml-csv` **84 → 75 ms**).

However, **265 ms of app-time gap remains against Bun 1.4.5 (299 ms)**, and **7 of the 10 apps currently gain 0 ms (or lose 1–2 ms) from `--jit`**:

> **Research Question:** Why does `ibex3 --jit` plateau at 564 ms (vs Bun 299 ms) on call-heavy and object/builtin-heavy real JS apps, how much of that gap is caused by (1) the JIT → INT call boundary, (2) missing/slow JIT compilation of call-heavy JS functions, and (3) VM runtime/builtin ceilings, and what architectural changes give the highest verified speedup per unit of complexity?

This research LLP documents exact measurements on `HEAD` `e5c239e` (Linux `x86_64`, AMD EPYC 9454, release build `--features jit`) so a blind 5-seat panel can brainstorm solutions before we commit to sub-RFCs (`LLP 0030.000+`).

---

## 2. Current 10-App Scoreboard (`e5c239e`)

3-run median internal JSON `ms` and process wall `ms` (`/tmp/notdz_*.ibc`, Bun `1.4.5`, Node `24`):

| App | `ibex3` INT | `ibex3` JIT | **Bun 1.4.5** | Node 24 | Gap (`JIT - Bun`) | Share of Gap | Wall JIT | Wall Bun |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `prettier-format-js` | 164 | 165 | **90** | 90 | **+75 ms** | **28.3%** | 183.4 | 121.4 |
| `protocols-msgpack-xml-csv` | 84 | 75 | **35** | 46 | **+40 ms** | **15.1%** | 83.1 | 51.9 |
| `search-etl-minisearch` | 105 | 71 | **38** | 52 | **+33 ms** | **12.5%** | 76.6 | 52.0 |
| `react-dom-ssr` | 56 | 58 | **28** | 36 | **+30 ms** | **11.3%** | 69.9 | 48.8 |
| `graphql-engine` | 65 | 67 | **43** | 47 | **+24 ms** | **9.1%** | 80.5 | 69.3 |
| `spatial-delaunay-rbush` | 66 | 42 | **18** | 31 | **+24 ms** | **9.1%** | 46.3 | 30.7 |
| `css-linter-postcss` | 42 | 43 | **20** | 26 | **+23 ms** | **8.7%** | 49.8 | 35.7 |
| `async-sse-pipeline` | 14 | 14 | **6** | 11 | **+8 ms** | **3.0%** | 19.5 | 17.2 |
| `react-tsx-native` | 20 | 20 | **12** | 26 | **+8 ms** | **3.0%** | 24.8 | 25.2 |
| `edge-api-hono` | 8 | 9 | **9** | 12 | **0 ms** | **0.0%** | 14.3 | 20.2 |
| **TOTAL** | **624** | **564** | **299** | **377** | **+265 ms** | **100%** | **648.2** | **472.4** |

Note: the parallel Non-JIT runtime lane (`Wave 25c`, in progress) is independently implementing a Native C Async Driver (`AsyncRun`/`AsyncResumeFulfilled`/`AsyncResumeRejected`) targeting `async-sse-pipeline` (`14 ms → ~7 ms`). Every other app's gap — **257 ms of the 265 ms** — lives in the structural problems analyzed below.

---

## 3. Empirical Finding #1: The JIT → INT Call Penalty & Call-Boundary Cost

### 3.1 Controlled 4-Way Microbenchmark (`500,000` calls, `/tmp/bench_call_4way.js`)

Four identical loops calling: (a) a tiny interpreted leaf (`leafInt`, declined via `try/catch` + zero arithmetic), (b) a tiny JIT-compiled non-inlined leaf (`leafJitNonInline`, 1-iter loop so acyclic CFG inliner won't inline it), and (c) an inlined leaf (`leafJitInline`):

| Mode | `→ INT` (ms / ns/call) | `→ JIT` non-inlined (ms / ns/call) | `→ inlined` (ms / ns/iter) |
|---|---:|---:|---:|
| `ibex3` INT (`dispatch.c`) | 13 ms (**26 ns**) | 18 ms (**36 ns**) | 15 ms (**30 ns**) |
| `ibex3` JIT (`--jit-threshold 2`) | **20 ms (40 ns, 1.54× slower!)** | **13 ms (26 ns)** | **9 ms (18 ns)** |
| **Bun 1.4.5** | 3 ms (**6 ns**) | 1 ms (**2 ns**) | 1 ms (**2 ns**) |
| **Node 24** | 3 ms (**6 ns**) | 3 ms (**6 ns**) | 3 ms (**6 ns**) |

(On an earlier MsgPack-shaped call-heavy test `/tmp/check_mp_noninline_call.ibc`, the penalty reached **18 ms JIT→INT vs 9 ms INT→INT — 2.0× slower**.)

### 3.2 Exact Anatomy of Why `JIT → INT` Costs 40 ns (and `JIT → JIT` Costs 26 ns)

Tracing the live disassembly of `crates/ibex-ssa/src/arch/x86_64_call.rs`, `crates/ibex-vm/src/dispatch_aot_helpers.c`, `crates/ibex-vm/src/aot_rt.rs`, and `crates/ibex-vm/src/dispatch.c`:

1. **`JIT → INT` crosses THREE ABI boundaries + a 776-byte C stack frame per call**:
   - First, hot JIT code executes `call_rel(direct_call_stub)` (`x86_64_call.rs:88`), probes `vm->jit_fns[cfid]`, sees `NULL`, and returns `miss` (`SCR1 = 0`).
   - Second, it jumps to `farcode`, calls `emit_save_alloc_caller_gprs()` (saving caller-saved GPRs + XMMs), and calls C `ibex_aot_compact_call_noleaf` (`dispatch_aot_helpers.c:858`, ~5 KiB object code) which re-validates `CELL_CLOSURE`, `cl_mod`, `cfid`, `CLASS_CTOR`, `cfm->code != NULL`, frame/reg stack limits, fills `nr[argc..nregs]`, decrements fuel, re-checks `vm->jit_fns[cfid] == NULL` + `jit_hotness[cfid]`, and calls **Rust** `ibex_aot_dispatch_interpreted` (`aot_rt.rs:472`).
   - Third, Rust `ibex_aot_dispatch_interpreted` acquires a `SlowEntryGuard` (`vm_from_state`), calls `vm.ensure_verified(fn_id)` (even though `aot_compact_call_finish` ALREADY checked `cfm->code != NULL` at line 757!), saves/restores `entry_fp`, and calls **`ibex_dispatch_enter`** (`dispatch.c:1124`).
   - Fourth, `ibex_dispatch_enter` is a **106 KiB** computed-goto function whose prologue (`objdump` on release `dispatch.o`) pushes 6 callee-saved GPRs, **`sub $0x308, %rsp` (776 bytes!)**, spills 14 precomputed `VmState` field pointers onto the stack (`lea 0xb4(%rdi), %rax; mov %rax, 0x168(%rsp)` × 10), reloads `regs`, `budget`, `fp`, `cage`, and finally jumps into the 256-entry jump table — only to tear down all 776 bytes on `OP_RET`!
   - By contrast, `INT → INT` inside `dispatch.c` stays inside the SAME `ibex_dispatch_enter` frame (`fp = nxt; regs = nr; ics = cfm->ics; NEXT_AT(code)` — zero C prologue, zero Rust FFI, zero 776-byte stack setup!).

2. **Even `JIT → JIT` costs 26 ns (vs Bun's 2 ns)** because:
   - `direct_call_stub` runs out-of-line, re-verifies closure/module/ctor/nregs/budget/stack, writes a full 64-byte `CallFrame` + clears `nr[argc..fregs]` in a scalar loop, saves/restores ALL caller-saved GPRs + XMMs via `emit_save_alloc_caller_gprs`, increments/decrements `vm->jit_depth`, reloads `R_CAGE`, and zeros the 4-entry `TA_CACHE`.
   - Meanwhile, the callee JIT prologue saves 6 callee-saved GPRs, allocates its own stack frame + `jit_root_stack` zeroing, loads `fm = &vm->funcs[fn_id]`, and reads `EntryReg`s back from `fp->regs[i]` in memory instead of receiving arguments in registers!

3. **Even `inlined` (`9 ms`, 18 ns/iter vs Bun's 2 ns/iter)** had an unexpected surprise: `leafJitInline` wasn't even inlined in `driverJitInline` (`fn#6` stayed 2.4 KiB) or still paid `LoadObjSlot` + boxing/guard overhead inside the loop.

---

## 4. Empirical Finding #2: Why Top Real-App Hot Functions Lose When Force-Compiled

We force-compiled (`IBEX_JIT_ONLY_FN=<fid> --jit-threshold 4`) the **16 hottest currently-declined JS functions** across the 6 biggest gap apps and measured 3-run median `ms`, code size, and deopt counts on `e5c239e`:

| App | Function (`fn#`) | Fuel % | INT | ONLY_FN | Delta | Hot B | Far B | Deopts | Root Cause |
|---|---|---:|---:|---:|---:|---:|---:|---:|---|
| `prettier` | `Qr` (`#109`) | 12.9% | 164 | 164 | +0 | 13.4K | 29.4K | **10** | **`NewCell` unsupported** (`pc=2`), immediately deopts & evicts! |
| `prettier` | `at3` (`#2459`) | 12.6% | 164 | 164 | +0 | 18.9K | 25.1K | 0 | 20 calls/invocation (`Call1:16` -> JIT→INT) + 30 `ArrayPush` |
| `prettier` | `ro2` (`#2358`) | 7.3% | 164 | **170** | **+6** | 27.7K | 75.3K | **5** | **`GetById` shape deopt** (`pc=37`) + 30 calls + 49 props |
| `prettier` | `z3` (`#1798`) | 7.6% | 164 | 164 | +0 | 2.8K | 2.0K | 0 | 6-inst WeakMap memo wrapper (`has`/`get`/`set` + `r(t)` JIT→INT) |
| `prettier` | `Df` (`#2150`) | 6.0% | 164 | 165 | +1 | 6.1K | 6.4K | **10** | **`CallBuiltin(410)` (`RegExpLitTest`) deopt** (`pc=19`) |
| `protocols` | `doDecodeSync` (`#186`) | ~35% | 84 | **87** | **+3** | 26.8K | 76.3K | 0 | **62 `CallProp`s** (`decodeUtf8String`, `pushMapState`, `complete` → JIT→INT); steady-state `82→86 ms` (+4 ms) |
| `protocols` | `doEncode` (`#129`) | 3.6% | 84 | **83** | **-1** | 4.3K | 5.1K | 0 | **Wins `-1 ms` already**, currently declined by `quick_profitability_precheck`! |
| `protocols` | `encodeArray` (`#141`) | ~5% | 84 | **82** | **-2** | 6.9K | 13.2K | 0 | **Wins `-2 ms` already**, currently declined! |
| `minisearch` | `executeQuerySpec` (`#85`) | **46.8%** | 105 | **113** | **+8** | 34.0K | 65.3K | **10** | **`CallBuiltin(574)` (`CopyDataProperties`) deopt** (`pc=25`)! |
| `minisearch` | `createPath` (`#38`) | **32.5%** | 105 | **107** | **+2** | 12.0K | 29.7K | **10** | **String indexing `key[pos]` (`GetByVal`) deopt** (`pc=98`)! |
| `graphql` | `executeFields` (`#1051`) | ~15% | 65 | **69** | **+4** | 13.5K | 30.1K | 0 | 10 calls/iter (`executeField` → JIT→INT) + `for..of` |
| `graphql` | `visit` (`#639`) | ~12% | 65 | **71** | **+6** | 25.6K | 87.0K | 1 | 27 calls/iter (`enter`/`leave` → JIT→INT) + 113 KiB codegen |
| `react-ssr` | `renderElement` (`#411`) | ~20% | 56 | **99** | **+43** | **69.3K** | **490.1K** | **12** | **42.7 ms compile time + 560 KiB codegen** (`1,221` insts, `96` calls, `347` props) + `Call argc=9` unsupported (`pc=1040`)! |
| `react-ssr` | `flushSubtree` (`#438`) | 4.1% | 56 | 56 | +0 | 8.7K | 21.7K | 0 | 14 calls/iter (JIT→INT) |
| `postcss` | `nextToken` (`#269`) | ~25% | 42 | 42 | +0 | **51.0K** | **101.1K** | 0 | **Wins `44→39 ms` steady-state**, but ~4–5 ms single-run compile time (152 KiB) cancels the gain on 1-shot run! |

### Five Structural Blockers Exposed by This Table

1. **Compile-time & code-size explosion on medium/large functions (`5–10×` bloat)**:
   - `renderElement` (`4.4 KiB` bytecode) produces **560 KiB** of machine code (`69K hot + 490K far`, **127× expansion**) and takes **~43 ms** to compile!
   - `nextToken` (`1.9 KiB` bytecode) produces **152 KiB** (`51K hot + 101K far`, **80× expansion**) and takes **~4–5 ms** to compile — wiping out its own `-5 ms` runtime speedup on a single run!
   - `doDecodeSync` (`1.2 KiB` bytecode) produces **103 KiB** (`27K hot + 76K far`, **85× expansion**), taking ~8 ms to compile.
   - `Delaunay.update` (`fn#12`) takes **+9.7 ms** to compile at `thr=1` (and is only called once, so without loop-backedge OSR or a fast baseline tier it never compiles!).
   - **Why is codegen 80–127× bytecode size?** Every `GetById`, `PutById`, `GetByVal`, `Call`, `CallProp`, and `StoreCell` emits its own fat `farcode` slow-path block (save all caller GPRs + XMMs + load args + helper call + restore all caller GPRs + XMMs + status check), PLUS every guard/call allocates a separate `DeoptState` stub that materializes 20–50 bytecode registers one by one in `farcode` (hence `490 KiB` of farcode for `renderElement`!), PLUS `O(B * I)` SSA/liveness/regalloc passes run linearly over thousands of expanded HIR ops.

2. **5 trivial missing HIR ops cause instant eviction on the #1–#2 hottest functions in Prettier & MiniSearch**:
   - `NewCell` (`Qr` `fn#109`, **12.9% of Prettier fuel** — instant deopt at `pc=2`).
   - `CallBuiltin` generic lowering (`CopyDataProperties` `bid=574` in `executeQuerySpec` `fn#85`, **46.8% of MiniSearch fuel** — instant deopt at `pc=25`; `RegExpLitTest` `bid=410` in `Df` `fn#2150` — instant deopt at `pc=19`). Currently `build.rs` only lowers `BID_ARRAY_APPEND_ITERABLE` / `BID_IS_FAST_ARRAY` / `BID_BIGINT_STEP` and declines other `CallBuiltin`s to `Terminator::Deopt`!
   - `GetByVal` on string indexing `str[pos]` (`createPath` `fn#38`, **32.5% of MiniSearch fuel** — instant deopt at `pc=98`, where `str[pos]` should be a 1-char ASCII `vm->ascii_chars[str[pos]]` load!).
   - `Call` with `argc > 8` (`renderElement` `fn#411` at `pc=1040`, `argc=9`).
   - Polymorphic `GetById` on `ro2` (`fn#2358`, `pc=37`): `GuardObjShape` monomorphic guard fires on AST node `.type` (which has 30+ AST shapes!) and triggers eviction instead of using inline `Pic4` / polymorphic load!

3. **Zero OSR / Loop-Backedge Compilation**:
   - `Delaunay.update` (`fn#12`, `31 ms INT → 18 ms JIT` vs Bun `9 ms`) is called **1 time** per Delaunay construction, so call-entry hotness (`thr=64`, or even `thr=2`) NEVER triggers on it — and `update` itself is 31 ms in INT! Similarly, `benchRun` / top-level loops in `graphql-engine` (`26.9%` fuel), `protocols`, and `minisearch` run large loops inside low-call-count outer functions.

4. **All-or-nothing call graph compilation (the "Valley of Death")**:
   - Because `JIT → INT` is **1.5–2.0× slower than `INT → INT`**, compiling a call-heavy caller (`doDecodeSync`, `at3`, `executeFields`, `visit`, `flushSubtree`) **hurts** performance unless its callees are *also* compiled or inlined — yet our profitability gate declines small call-heavy/object-heavy callees, creating a catch-22 where neither caller nor callee gets compiled!

5. **Polymorphic / object-heavy codegen inside JIT is still barely faster than `dispatch.c`**:
   - Even with 0 deopts and steady-state warmed code, `nextToken` only improves `44 → 39 ms` (`1.13×`) vs Bun's `20 ms` (`2.2×`), and `doDecodeSync` regresses `82 → 86 ms`.
   - Why? `GetById` on polymorphic AST nodes (`Prettier`, `GraphQL`, `React`) calls `get_by_id_stub` + full 4-way `Pic4` scan + `unpack_sv_stub`; `PutById` calls `put_by_id_stub`; `Call` saves/restores 16+ caller regs + calls `direct_call_stub`; `StoreCell` calls `store_cell_stub`. Meanwhile `dispatch.c` ALREADY runs those exact same C fast paths in-register with zero caller-save spills!

---

## 5. Empirical Finding #3: Phase Breakdown & Non-JIT Runtime / Builtin Ceilings

Phase-level wall/app timings (`INT` / `JIT` / `Bun 1.4.5`) reveal where time is actually spent in the biggest gap apps:

### 5.1 `protocols-msgpack-xml-csv` (`84 INT / 75 JIT / 35 Bun` — **+40 ms gap**)

| Phase | INT | JIT | **Bun** | Gap (`JIT - Bun`) | Where time is spent |
|---|---:|---:|---:|---:|---|
| **MsgPack Encode** (`4×`) | 28 ms | **20 ms** | **6 ms** | **+14 ms** | `doEncode` (`fn#129`, declined!), `encodeObject` (`#139`), `encodeArray` (`#141`), `encodeNumber`/`encodeString`/`writeU8`/`ensureBufferSizeToWrite`, `utf8Count`/`utf8EncodeJs` (already JITted), `Object.keys`, `Date`/`ArrayBuffer` `instanceof` (now C-fast in Wave 25b, was 56% of CPU samples before Wave 25b!) |
| **MsgPack Decode** (`4×`) | 35 ms | **33 ms** | **7 ms** | **+26 ms** | `doDecodeSync` (`#186`, declined; 62 `CallProp`s!), `StackPool.top` (`5.3%` fuel), `get length` (`5.3%` fuel), `stateIsMapKey` (`4.4%` fuel), `readHeadByte`/`readU8`/`complete`/`pushMapState`/`pushArrayState`, `utf8DecodeJs` (already JITted + Wave 18d `ArrayAppendIterable` fast path) |
| **XML Parse** (`fast-xml-parser`) | 15 ms | 16 ms | 15 ms | +1 ms | **Already at parity with Bun!** (`RegExp` + `String.replace` + object building) |
| **XML Build** (`json2xml`) | 5 ms | 5 ms | 4 ms | +1 ms | Near parity |
| **CSV Parse** (`papaparse`) | 2 ms | 2 ms | 3 ms | **-1 ms** | **Faster than Bun!** |

**Crucial insight:** **100% of Protocols' 40 ms gap (+14 ms encode + 26 ms decode) is pure JS execution inside MsgPack `Encoder` and `Decoder`!** XML and CSV are ALREADY at or beating Bun! Yet `doEncode`, `encodeObject`, `encodeArray`, and `doDecodeSync` are ALL still running in the interpreter because of the JIT→INT call penalty and compile-time bloat!

### 5.2 `search-etl-minisearch` (`105 INT / 71 JIT / 38 Bun` — **+33 ms gap**)

| Phase | INT | JIT | **Bun** | Gap (`JIT - Bun`) | Where time is spent |
|---|---:|---:|---:|---:|---|
| **`addAll(docs)`** (indexing) | 29 ms | **30 ms** | **14 ms** | **+16 ms** | `createPath` (`fn#38`, **32.5% of total fuel** — declined/deopts on `key[pos]`), doing tight `for (const k of node.keys())` on small radix-trie `Map`s + `key[pos] === k[0]` + `k.slice(offset)` + `new Map()` + `node.get`/`set`/`delete` |
| **`search()` + `JSON.stringify`** (`72` queries) | 75 ms | **40 ms** | **25 ms** | **+15 ms** | `executeQuerySpec` (`fn#85`, **46.8% of total fuel** — deopts on `CopyDataProperties`), `fuzzySearch` (already JITted, cut 35 ms!), `Array.prototype.sort` (`12.4%` CPU samples), `JSON.stringify` (`6.2%` CPU samples, `74` calls) |

### 5.3 `prettier-format-js` (`164 INT / 165 JIT / 90 Bun` — **+75 ms gap, 28% of total!**)

Fresh `--stats-detail` and `--fuel-profile` on `e5c239e`:
- **Compiled**: only 15–17 small helper functions; **top 8 fuel functions (57% of total fuel: `Qr`, `at3`, `z3`, `ro2`, `nextTokenStartSince`, `Df`, `nextTokenInLineStartSince`, `tp2`) ALL run in the interpreter!**
- **Why Prettier is hard**:
  - Flat call-graph profile: hundreds of 10–150 line AST visitor & doc-builder functions calling each other polymorphically (`p2`, `D2`, `kt3`, `ro2`, `tp2`, `at3`, `Qr`, `z3`).
  - Heavy `GetById` polymorphism on AST nodes (`slow_get=4,166`, `pic_full=630` — mostly `.type` with 30+ AST shapes; `pic_cold=2,658`), `define_own=1,970`, `get_val=926`, `put_val=849`, `minor_gcs=5` (`3.1 ms`).
  - Hot builtins/ops: `CopyDataProperties(574)` (`115` slow calls, `2.4%` CPU — `{ ...t, value: o, ... }` inside `Qr`!), `WeakMap.has/get/set` inside `z3` (`7.6%` fuel), `RegExp.test` (`130` slow calls) & `String.prototype.replace`/`replaceAll` (`4.4%` CPU), `Map.set` (`134` slow calls), `Symbol()` (`295` calls, ~0 ms wall time), `Array` spreads & `Array.push` (`30` pushes per `at3` call).
  - Even `dispatch.c` vs Bun on Prettier is only **1.82×** (`164 ms` vs `90 ms`) — meaning a **fast baseline/template JIT** (zero compile bloat, fast inline PICs, fast JIT↔JIT calls, zero JIT→INT penalty) that compiles the whole hot call graph of Prettier in `<5 ms` total could plausibly beat or tie Bun!

### 5.4 `spatial-delaunay-rbush` (`66 INT / 42 JIT / 18 Bun` — **+24 ms gap**)

Phase breakdown (`/tmp/del_phases.ibc`):
- `del` (`Delaunay.update`): `31 INT / 18 JIT / 9 Bun` (**+9 ms**). `update` (`fn#12`) is called once (`thr=64` never compiles it!).
- `find` (`Delaunay.find` + `_step`): `20 INT / 8 JIT / 2 Bun` (**+6 ms**). `_step` (`fn#72`, `29%` of total fuel) still fails to hoist `GuardTypedArray` on `halfedges` (`bb14` inside loop, not preheader) and boxes `triangles[e] === i` into `BoxF64 + TaggedStrictEq`, and `find` calls `this._step` via non-inlined 3-arg call.
- `load` (`RBush.quickselect`): `5 INT / 7 JIT / 3 Bun` (**+4 ms**). `fn#82` (`quickselect`) deopts 10× at `pc=341` and fails to inline `compareMinX`/`compareMinY` (`13%` of total fuel!) because `callee_ic_hints` is empty / polymorphic across `compareMinX` and `compareMinY`!
- `vor` (`Voronoi._init`): `5 INT / 6 JIT / 4 Bun` (**+2 ms**).
- `search` (`RBush.search`): `6 INT / 4 JIT / 3 Bun` (**+1 ms** — Wave 19a fixed this!).

### 5.5 `react-dom-ssr` (`56 INT / 58 JIT / 28 Bun` — **+30 ms gap**), `graphql-engine` (`65 INT / 67 JIT / 43 Bun` — **+24 ms gap**), `css-linter-postcss` (`42 INT / 43 JIT / 20 Bun` — **+23 ms gap**)

- **`react-dom-ssr`**: `IncidentDrawer` (`19.2%` fuel), `fmtUsd` (`18.6%` fuel — string concat/slice/regex), `pushStringAttribute` (`11.1%`), `renderElement` (`6.1%` self, huge `4.4 KiB` dispatcher), `pushStartGenericElement` (`5.1%`), `flushSubtree` (`4.1%`). Only **1 function** is JIT-compiled!
- **`graphql-engine`**: `getRecursivelyReferencedFragmentsForOperations` (`27.5%` fuel), `benchRun` (`32.8%`), `issueCount` (`21.8%`), `parseImpl` (`10%`), `executeFields`/`executeField`, `visit`. Only **4–6 functions** are JIT-compiled!
- **`css-linter-postcss`**: `fromOffset` (`28.9%` fuel — already JITted), `nextToken` (`1.9 KiB`, wins `-5 ms` steady state if compile time drops from `~4 ms → <0.5 ms`), `getPosition`, `walk`, `other`, `raw`. Only **4 functions** are JIT-compiled!

---

## 6. Architectural Tension & Design Space to Brainstorm

Look at the two-tier picture in `LLP 0029` vs what we actually built:

We currently have **ONE tier** in `crates/ibex-ssa/`: a heavy optimizing CFG-SSA compiler (`build -> prove -> rules -> liveness -> regalloc -> x86_64`) that:
- Excels on **tight numeric / TypedArray / string-byte loops** (`mixHash`, `fuzzySearch`, `_addTriangle`, `_legalize`, `utf8Count`/`utf8EncodeJs`/`utf8DecodeJs`, `RBush.search`), cutting them `2–4×` — and has clear high-ROI targeted wins left (`Delaunay._step`, `RBush.quickselect`, `createPath`, `executeQuerySpec`, `nextToken`, `doEncode`/`encodeArray`).
- **Struggles badly on general call-heavy / object-heavy / large JS functions** (`Prettier`, `MsgPack.doDecodeSync`, `GraphQL`, `React SSR`, `PostCSS.nextToken`) because:
  1. **Code size & compile latency are 80–127× bytecode** (dominated by per-site `farcode` helper wrappers + per-deopt register-materialization stubs + `O(N*B)` SSA passes).
  2. **The `JIT → INT` boundary costs 40 ns/call** (1.5–2× worse than `INT → INT`!) because it bounces through `direct_call_stub -> farcode -> C aot_compact_call_finish -> Rust ibex_aot_dispatch_interpreted -> 776-byte ibex_dispatch_enter`.
  3. **The `JIT → JIT` call boundary still costs 26 ns/call** (vs Bun's 2 ns) due to full `CallFrame` materialization, full caller-save spills, and memory-passed args.
  4. **Profitability gates reject 95% of hot call-heavy functions** precisely because of (1) and (2) — leaving 70–95% of Prettier, GraphQL, React SSR, PostCSS, and MsgPack Decode in the C interpreter!
  5. **No loop-backedge OSR / hotness** leaves 1-call hot-loop functions (`Delaunay.update`, `benchRun`, `getRecursivelyReferencedFragmentsForOperations`) stuck in the interpreter.

### Concrete Axes for the Panel to Evaluate & Brainstorm

We want the 5-seat panel to challenge our framing AND brainstorm the highest-leverage architecture across these axes (or propose a completely different architecture we haven't considered):

1. **Axis A — Eliminating the `JIT → INT` 40 ns Penalty (and shrinking `JIT → JIT` 26 ns → <8 ns)**:
   - How do we make `JIT → INT` at least as fast as `INT → INT` (or eliminate the boundary)?
   - Ideas to stress-test:
     - **Direct C fast-path `JIT → INT`** (bypassing Rust `ibex_aot_dispatch_interpreted` and `SlowEntryGuard` + `ensure_verified` when `cfm->code != NULL`, or splitting a tiny lean-frame `ibex_dispatch_leaf` / tail-call interpreter trampoline without `sub $0x308, %rsp`?)
     - **A super-fast Tier-1 Baseline / Copy-and-Patch / Template JIT** (`<0.1 ms` compile time, `~4–8×` bytecode size, ZERO SSA/liveness/deopt bloat, compiling *every* function at `thr=8–16` so **99% of calls are `JIT → JIT`** and `JIT → INT` almost never happens!)?
     - **Unified VM Frame + Register Calling Convention** (pass `argc` / first 2–4 args in registers, keep `fp` lightweight, caller-save only live regs instead of all 16 GPRs+XMMs, inline monomorphic direct call to known `jit_fns[cfid]` without `direct_call_stub`?)
     - **Outlining shared slow-path & deopt trampolines** (compact side-table deopt metadata + single shared deopt handler instead of 490 KiB of per-PC register-store stubs, shrinking compile time & code size by **10×** so Tier-2 SSA can compile `nextToken`/`doDecodeSync`/`renderElement`/`visit` in `<0.5 ms`?)

2. **Axis B — Unlocking the 7 Flat Apps (`Prettier`, `Protocols/MsgPack`, `MiniSearch`, `React SSR`, `GraphQL`, `PostCSS`, `Delaunay`)**:
   - **Prettier (+75 ms)** & **React SSR (+30 ms)** & **GraphQL (+24 ms)**: Would a fast **Tier-1 Baseline/Template JIT** (or dramatically shrunk/sped-up Tier-2 SSA with compact side-table deopts + `NewCell` + generic `CallBuiltin` + inline `Pic4` non-deopting `GetById`) beat `dispatch.c` by `1.5–2×` on polymorphic AST/DOM code — OR is a baseline JIT barely faster than our already heavily-tuned computed-goto `dispatch.c`? *(Critical question: how much speedup over a 106 KiB computed-goto C interpreter with inline PICs does a baseline JIT actually get on JS property/call code?)*
   - **MsgPack Encode/Decode (+40 ms)**: `doDecodeSync` (`26 ms` gap) + `doEncode`/`encodeObject`/`encodeArray` (`14 ms` gap) — almost 100% monomorphic method calls on `this` (`Encoder`/`Decoder`) + `DataView` + `StackPool`. What is the cleanest path to `2–3×` speedup here (e.g. compiling the whole `Encoder`/`Decoder` class methods + fast monomorphic `CallProp` dispatch + wider CFG inlining of `readHeadByte`/`complete`/`top`/`get length`/`stateIsMapKey`/`writeU8`/`encodeNumber`)?
   - **MiniSearch (+33 ms)**: `addAll` (`+16 ms`, `createPath` `Map.keys()` loop + `str[pos]` indexing + `Map.get/set/delete` on tiny radix-trie nodes) and `search` (`+15 ms`, `executeQuerySpec` blocked by `CallBuiltin(574)` + `Array.sort` + `JSON.stringify`). What wins both?
   - **Delaunay/RBush (+24 ms)**: OSR / backedge hotness for `Delaunay.update` (`+9 ms`), `Delaunay._step` TA hoist + unboxed eq (`+6 ms`), `RBush.quickselect` polymorphic/cloned `compareMinX`/`compareMinY` inlining (`+4 ms`).

3. **Axis C — Remaining High-ROI Non-JIT / Shared Runtime Bottlenecks**:
   - Which runtime/builtin ops are genuinely large wall-time fractions across the 10 apps even if 100% of JS were JIT-compiled (e.g. `CopyDataProperties` in `Qr` & `executeQuerySpec`, `Map.keys()` / `Map` iterator allocation & small-Map ops in `createPath`, `WeakMap` inline check in `z3`, `String.prototype.replace`/`replaceAll` & `RegExp.test` in Prettier/XML, `JSON.stringify`/`JSON.parse` in `async-sse` & `minisearch`, `Object.keys`, `NewCell` / closure allocation)?
   - Beware `--cpu-profile` sampling bias: `ibex-inspect` samples at C/Rust boundaries and fuel ticks, which can over-weight Rust-boundary builtins (e.g. `Symbol()` showed `9.5%` samples in Prettier but `0 ms` wall time!). Every candidate must be ranked by **actual wall-time ms**, not sample count alone.

4. **Axis D — Architectural Simplicity, Budgets & Verification**:
   - `rules/RULES.md` binds: 1,500 lines/source file, 5 blocking checks (`<= 60s`), `<= 15` docs in `llp/current/`, exact deterministic `--fuel` / `--step-fuel` parity, `IBEX_GC_STRESS=1` safety, W^X safety, and `0 B` default-build overhead (`#[cfg(feature = "jit")]`).
   - What is the **minimum set of orthogonal, cleanly-decomposable sub-RFCs** (`0030.000`, `0030.001`, ...) that gets `ibex3 --jit` from **564 ms → <300 ms** (beating Node cleanly across the board and closing on or beating Bun 299 ms) without turning `crates/ibex-ssa` into an unmaintainable sprawling compiler?

---

## 7. Panel Brainstorm Synthesis (5 Seats, 4 Families, Blind)

Verbatim individual panel brainstorm artifacts are archived under `llp/reviews/0030-closing-jit-boundary-and-real-app-gap.{neon,fable,astra,opus,grok}.md`.

### 7.1 Unanimous / Cross-Family Consensus (4–5 of 5 Seats)
1. **Do NOT build a separate naive template/copy-and-patch baseline JIT right now (4/5 seats: Fable, Astra, Opus, Grok; Neon agrees naive template fails and sequences slimming + shared stubs first).** `dispatch.c` already fuses inline `Pic4` + `mega_get` + zero-FFI `INT → INT` closure entry. A separate template tier calling the same stubs would hit the same ~1.13× ceiling (`nextToken`) while doubling the compiler/GC/fuel-parity surface. **Decision:** Keep `dispatch.c` as the baseline, slim & accelerate the existing SSA compiler (`0030.000`–`0030.003`), and gate any fast/quick tier strictly on measured post-`0030.002` data.
2. **Collapse compile latency & farcode bloat FIRST (`0030.001`) — it's an implementation bug, not an inherent cost of SSA (5/5 seats).** Verified bugs in `crates/ibex-ssa/`:
   - `lir.rs:84-195`: `Vec<HashSet<ValId>>` fixpoint cloning + per-edge `succ_params` `HashSet` allocations.
   - `x86_64_stubs.rs:1025-1109`: `is_val_only_used_in_term` rescans all `hir.insts`, `hir.deopts`, and `hir.blocks` per block.
   - `x86_64.rs:171`: linear `Vec::iter().find` in `alloc_deopt_stub`; dead `_dlbl` allocated at every `Call`/`CallProp`/`Construct`/`TaggedAdd` (`x86_64_call.rs:465, 682, 761, 1265`).
   - `x86_64_stubs.rs:895` + `x86_64_call.rs:611`: open-coded per-PC deopt, budget-flush, and throw register materialization loops duplicate the same `reg_map` up to 3× per call site (producing `490 KiB` of farcode in `renderElement`).
   - `lib.rs:135`: loop-free functions still run full `prove ×2`, GVN, and sinking.
   - Per-function re-emission of shared stubs + duplicated per-site `farcode` helper wrappers.
3. **Eliminate self-inflicted deopt cliffs & instant function eviction (`0030.000`) (5/5 seats).**
   - `build.rs:1362`: widen `CallBuiltinOp` to lower all supported C fast-path builtins (`CopyDataProperties(574)`, `RegExpLitTest(410)`, etc.) via existing `ibex_jit_call_builtin`.
   - Add `NewCell` nursery fast path (`Qr`), widen `Call` `argc > 8` (`renderElement` — emitter already supports it at `x86_64_call.rs:570`), and fix string `GetByVal` non-deopting miss (`createPath`).
   - Turn shape misses on `GetById`/`PutById`/`LoadObjSlotPoly2` into **site-local soft IC fallbacks** (`call_rel(get_by_id_stub)`) instead of full-function deopt + eviction (`ro2`, `quickselect`).
   - Fix `jit_rt.rs:113, 138`: remove per-deopt `std::env::var_os`, stop evicting whole functions on cold/polymorphic exits; fix `vm_config.rs:425` to visit only active `jit_root_stack[..active_len]` instead of all `8,192` slots on every minor GC.
   - Wire `CompactGetById` return code `2` (getter resolved, `dispatch_aot_helpers.c:191`) in `x86_64_mem.rs:973` instead of falling through to a second slow lookup!
4. **Fix the mixed-tier call boundary & monomorphic `JIT → JIT` call protocol (`0030.002`) (5/5 seats).**
   - **Prepared-frame C `JIT → INT` entry**: `dispatch_aot_helpers.c:826` already verified `cfm->code != NULL` at line 757 — enter `ibex_dispatch_enter` directly in C (saving/restoring `entry_fp`, matching `dispatch_fast_w21.c:297`), dropping the Rust `ibex_aot_dispatch_interpreted` (`SlowEntryGuard` + redundant `ensure_verified`) round-trip.
   - **Lean `JIT → JIT` calls**: live-register-only caller-save mask (instead of always pushing all 4 GPRs + all function-used XMMs), inline monomorphic direct call (`cfid` / `nregs` / flags baked in, single-copy args directly into `nr[]`, skip `undef`-fill for Tier-2 targets), conditional `TA_CACHE` invalidation + stack-frame shrink when `!uses_ta_cache`.
   - **Inline hit-path `Pic4` / monomorphic `GetById` + `PutById` (`PIC_ADD_INLINE` + `mega_get`)** so JIT property access beats `dispatch.c`'s inline `L_get_by_id_body`.
5. **Widen targeted method/getter/2-way-callback inlining + geometry loop fixes + selective OSR (`0030.003`) (5/5 seats).**
   - Inline tiny monomorphic MsgPack methods (`<= 24` insts) + `PIC_PROTO_GETTER` (`get length`, `top`), 2-way polymorphic `compareMinX`/`compareMinY` in `RBush.quickselect`, `Delaunay._step` TA preheader hoist + `TaggedStrictEq(BoxF64, BoxF64) -> F64Cmp`, and selective loop-header OSR piloted on `Delaunay.update` (zero hot-path interpreter cost via `L_refill_budget` / gated backedge counter).
6. **Wall-time-priced shared VM/builtin ceilings (`0030.004`) — ships to ALL builds incl. iOS/Exact3 (5/5 seats).**
   - Non-allocating `for (const k of map.keys())` (`MiniSearch.createPath` `addAll`, +16 ms gap), `CopyDataProperties` shape-pair copy plan (`Prettier Qr` + `MiniSearch`), `Array.prototype.sort` comparator/key-sort fast path, and wall-time-verified `String.replace`/`RegExp` + `WeakMap` + `JSON.stringify` fast paths.

### 7.2 Honest Target Calibration
The panel (4/5 seats: Fable, Astra, Opus, Grok) flagged that `<300 ms` across all 10 apps in one pass is not yet backed by attribution data for the remaining Prettier/React/GraphQL interpreter time — `0030.000`–`0030.004` has a realistic landing zone of **~380–450 ms** (beating or matching Node 24's 377 ms internal time and extending the wall-time lead over Bun/Node), with a **hard decision gate after `0030.002`** to decide whether a fast quick-compile tier (`0030.005`) or further runtime/GC work is needed to cross Bun's **299 ms** internal mark.

### 7.3 Sub-RFC Series (`0030.000`–`0030.004`)
1. **[LLP 0030.000](./0030.000-jit-attribution-no-cliff-lowering-and-soft-ics.rfc.md)** — **Implemented** (`9682570`): Attribution Counters, No-Cliff Lowering (`NewCell`, Frame-Independent `CallBuiltin` Allowlist, `DefineOwn`, `argc <= 64`, `rc == 2` Getters), Per-PC `despec_pcs` Adaptive Recompile & Active-Prefix GC Root-Scan Fix
2. **[LLP 0030.001](./0030.001-ssa-compile-cost-collapse-and-compact-exits.rfc.md)** — **Implemented** (`9682570`, `5651050`, `7ceaec7`): Linear Bitset Liveness, `O(1)` Use Counts, Loop-Free Fast Schedule, RIP-Relative Embedded Exit Tables + Two-Phase GC-Safe `HandleExit`, Shared Epilogue, and Unified Arm A/B Shared VM Stub Blob (`VmState::jit_stubs`)
3. **[LLP 0030.002](./0030.002-mixed-tier-call-contract-and-inline-pics.rfc.md)** — **Implemented** (`ad5b1f8`, `7ceaec7`): Prepared-Frame C `JIT → INT` Entry (`40 ns → 30 ns`), Live-Only Caller-Save Masks, 128-Bit `movdqu` Undefined-Fill & Inline 1st-Entry `Pic4` + `mega_get` + `PIC_ADD_INLINE`
4. **[LLP 0030.003](./0030.003-method-getter-inlining-loop-precision-and-osr.rfc.md)** — **Implemented** (`ad5b1f8`, `72e78c6`, final commit): Tiny-Callee 64-Site Budget, `PIC_PROTO_GETTER` Inlining, 2-Way Polymorphic Callback Inlining (`IsClosureFn`), Geometry/Nested-TA Loop Precision (`Delaunay._step`, `CachedKeyDecoder.find`), & Selective Same-Frame Loop-Header OSR (`osr.rs`)
5. **[LLP 0030.004](./0030.004-shared-vm-builtin-ceilings-map-keys-spread-sort.rfc.md)** — **Implemented** (`438310b`, `77d1783`): Shared VM Builtins (`Q("at", ...)` 1-Elem Rest + `call`/`apply`/`String.at`, `Map.keys()`, `O(1)` `L_call_native_slow` Switch, 6-Arg Tail-Call Helpers)

---

## 8. Post-Implementation Results & Honest Decision Gate (`0030.000`–`0030.004`)

### 8.1 Verified Microbenchmark & Code-Size Improvements
- **`JIT → INT` call boundary (`/tmp/bench_call_4way.js`, 500k calls):** `40 ns → 30 ns` (`-25%`), `JIT → JIT`: `26 ns → 24 ns`.
- **Compile latency & farcode collapse (`0030.001`):**
  - `React.renderElement` (`fn#411`): compile `42.7 ms → 16.3 ms` (`-62%`), farcode `490 KiB → 340 KiB`.
  - `PostCSS.nextToken` (`fn#269`): compile `~5 ms → 3.2 ms`, farcode `101 KiB → 68 KiB`; runs `41 ms` vs `44 ms` INT when force-compiled.
  - `MsgPack.doDecodeSync` (`fn#186`): compile `~8 ms → 2.8 ms`, farcode `76 KiB → 60 KiB`.
  - Shared VM stub blob (`x86_64_vm_stubs.rs`): eliminated `~1,400` lines of per-function stub emission (`unpack_sv`, `pack_sv`, `strict_eq`, `store_cell`, `get_by_id`, `put_by_id`, `get_by_val`, `put_by_val`) across both Arm A and Arm B.
- **No-cliff & loop precision (`0030.000` + `0030.003`):**
  - `Delaunay._step` (`fn#72`): ALL 3 loop TypedArrays (`triangles`, `coords`, `halfedges` incl. conditional `bb14`) promoted to hoisted `LoadTaDataPtr` + `LoadTaElemFast`; `spatial-delaunay-rbush` down to **`40–41 ms`** (from `66 ms` INT).
  - `CachedKeyDecoder.find` (`fn#162`): nested `record.bytes` promoted via `obj_slot_ta_kinds` + `GetByVal(GuardTypedArray, BoxF64)` to 2× `LoadTaElemFast` + `F64Cmp` (zero boxing, zero `GetByVal`).
  - `RBush.quickselect` (`fn#82`): 2-way polymorphic `compareMinX`/`compareMinY` callback inlined via non-deopting 3-way `IsClosureFn` diamond with zero post-recompile deopts.
  - `ibex-ssa` E2E verification suite expanded to **10/10** tests (covering `NewCell`, `DefineOwn`, allowlisted `CallBuiltin`, `argc=9`, `rc==2` getters, `PIC_PROTO_GETTER` + mutation, 2-way polymorphic callbacks + 3rd fallback, mixed-`inline_cap` same-shape `GetById`, and nested-frame same-frame OSR return/throw/mid-deopt under `IBEX_GC_STRESS=1`, `verify_always=true`, `clobber_dead=true`, and `--step-fuel 7/13`).

### 8.2 Interleaved `N = 5` 10-App Scoreboard & Next-Stage Decision Gate
Interleaved `N = 5` median on Linux `x86_64` (release `--features jit`, `/tmp/notdz_*.ibc`; Bun 1.4.5 `297–299 ms`, Node 24 `367–370 ms`):
- **Pre-`0030` baseline (`e5c239e`):** `624 ms` INT / `564 ms` JIT (`648.2 ms` wall vs Bun `472.4 ms`, Node `749.8 ms`).
- **Post-`0030.000`–`0030.004`:** `614–627 ms` INT / **`550–561 ms` JIT** (`633–648 ms` wall — beating Node 24's `736 ms` wall by **~90–100 ms**, with `search-etl-minisearch` **106 → 68 ms** [`-38 ms`], `spatial-delaunay-rbush` **66 → 41 ms** [`-25 ms`], `protocols-msgpack-xml-csv` **83 → 75 ms** [`-8 ms`], `css-linter-postcss` **44 → 43 ms** [`-1 ms`]).
- **Honest Decision Gate Finding:** As predicted by the Pass 1/2 panel, the remaining **~250 ms gap to Bun (299 ms)** is concentrated in **7 call-heavy / dynamic-JS apps** (`prettier-format-js` `164 vs 90 ms`, `protocols` MsgPack `doDecodeSync`/XML `getAllMatches` `75 vs 34 ms`, `react-dom-ssr` `59 vs 29 ms`, `graphql-engine` `67 vs 44 ms`, `css-linter-postcss` `43 vs 20 ms`) where `dispatch.c` still runs most JS bytecode because:
  1. Single-pass `ibex-ssa` compile time (`2.8–16 ms` on 1–4 KiB dispatchers) + per-call `CallFrame` materialization still outweighs 1-shot run speedup on giant call-heavy functions (`doDecodeSync`, `renderElement`, `nextToken`, Prettier's AST walkers), and
  2. Shared VM builtins (`getAllMatches` `RegExp` exec, `String.prototype.replace`, `WeakMap`/`Map` iteration in `createPath`, async Promise microtask frames) remain interpreter/runtime ceilings.
- Closing `550 ms → <300 ms` therefore gates directly on a dedicated next-phase architecture (`LLP 0031+`): a sub-millisecond fast tier (`<0.3 ms`/fn) with direct in-register `CallMono` / inline-PIC compilation for call-heavy JS, paired with native `RegExp` / `Map`-iterator / async-frame VM ceilings.
