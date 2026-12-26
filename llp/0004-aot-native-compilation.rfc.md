# LLP 0004: Ahead-of-Time (AOT) Native Compilation for ibex3

**Type:** RFC
**Status:** Active
**Systems:** Compiler, VM, Bytecode, Heap, CapSec, AOT
**Author:** Charlie Cheever
**Date:** 2026-12-02
**Revised:** 2026-12-02 (Finalized after three-family blind panel review by Claude, Gemini, and Codex `gpt-6.2-astra`: mandatory `-ffp-contract=off` and no fast-math; complete `fp->regs` materialization at every safepoint with `ETAG_UNDEFINED` initialization; `entry_fp` boundary + single-frame `ibex_slow_find_handler_in_frame` unwinding + nested-frame `DISPATCH_BUDGET` OSR exit; native `aot_depth` stack guard; `f64_to_u64` canonical NaN re-boxing; fuel-chunked vectorizable loops.)
**Related:** LLP 0000, LLP 0001, LLP 0002, LLP 0003

## Summary

`ibex3`'s bytecode interpreter already beats Hermes on **21/21** canonical benchmarks (1.05×–7.54× faster, 8.0× smaller binary at 0.87 MiB, 2.5×–3.2× lower RSS) and beats Bun/Node on cold boot, `j3-json-1m`, and `j6-marked`. However, on tight compute loops (`m-loop`, `j1-*`, `j7-u8-16m`) and dense call microbenchmarks (`m-call*`), any bytecode interpreter hits a fundamental 5×–10× ceiling against JIT engines (Bun/JSC and Node/V8) due to per-instruction dispatch and register-file memory traffic.

Because iOS forbids writable-executable JIT pages and `rules/NOT-DOING.md` explicitly routes hot compute to **AOT compilation** (not a runtime JIT), this RFC specifies **`ibex-aot`** — a Static-Hermes-style ahead-of-time native compiler that lowers verified `.ibc` bytecode modules directly to native machine code linked against `ibex-vm`'s existing runtime, GC, shapes, 4-entry PICs, deterministic fuel, and capability-security invariants.

## Goals & Non-Goals

### Goals
1. **iOS-safe, zero-JIT native speed:** Reach **V8/Bun-class execution speed** (5×–15× faster than the `ibex3` interpreter, approaching or beating Bun/Node V8) on hot JS/TS loops, polymorphic object kernels (`j1-*`), `Uint8Array` loops (`j7-u8-16m`), and call-heavy code (`m-call*`, `j4-schema`, `j5-gen`), with zero runtime code generation.
2. **100% ABI, GC, fuel, and capability-security parity:** AOT-compiled functions share `VmState`, `CallFrame`, `Pic4`, `ShapeTable`, `Heap` (generational copying GC with write barriers), deterministic resumable fuel (`fuel_budget_left`), exception handling, and `HostCap`/`lockdown_intrinsics` with the `.ibc` interpreter — **zero semantic divergence** and **zero duplicate runtime code**.
3. **Transparent mixed-mode execution:** AOT functions and interpreted `.ibc` functions call each other seamlessly in both directions (closures, recursion, callbacks, native built-ins, `eval` when enabled). Hot Exact3 modules can be AOT-compiled into the app binary while OTA-shipped modules run on `.ibc`.
4. **Small code footprint & fast build times:** Emitted native code stays compact (keeping AOT binaries tiny compared to Bun/Node) and compiles cleanly on Linux x86-64, macOS arm64, iOS arm64, and Android arm64.

### Non-Goals
- No runtime JIT or dynamic machine code emission.
- No separate runtime library or incompatible object/GC layout for AOT code.
- No requirement for TypeScript type annotations to be sound for memory safety — all optimizations either stay sound under JS semantics (e.g. NaN-boxed guards, shape/PIC checks, TypedArray header guards) or deopt cleanly to the exact `ibex_slow_*` helper.

## Architectural Forks (for Panel Review)

### Fork 1: Codegen Backend — C99 via Clang (`-O3`) vs. Cranelift vs. LLVM IR
- **Option A (Proposed): `.ibc` → C99 source compiled by Clang (`-O3`)** sharing `crates/ibex-vm/src/dispatch_abi.h` verbatim.
  - *Pros:* Zero new multi-megabyte compiler-backend crate dependencies (keeps `ibex3c` fast and small); instant world-class x86-64 + arm64 register allocation, loop vectorization (AVX2/NEON auto-vectorizing `j7-u8-16m`!), inlining, and LTO with `ibex-vm`; automatic iOS/macOS/Android/Linux toolchain support; debuggable with standard Clang UBSan/ASan and `lldb`; directly reuses `dispatch_abi.h` inline helpers (`pack_sv`, `unpack_sv`, `check_write_barrier`, `Pic4`, `VmState`).
  - *Cons:* Requires a C compiler (Clang/GCC) at AOT build time (already required for iOS/Rust native builds anyway; not needed at runtime).
- **Option B: Direct Cranelift object emission (`cranelift-object`).**
  - *Pros:* Pure Rust AOT toolchain without invoking `clang`.
  - *Cons:* Adds ~50 crates and ~8 MiB to `ibex3c`; weaker loop auto-vectorization and scalar optimization than Clang `-O3`; must manually mirror every C struct offset/ABI helper.
- **Option C: Emit LLVM IR text/bitcode.**
  - *Pros:* Full LLVM optimization power.
  - *Cons:* Brittle across LLVM versions, verbose to emit cleanly compared to C99, loses `dispatch_abi.h` header sharing and Clang UBSan diagnostics.

### Fork 2: Register Allocation & Precise GC Rooting in AOT Functions
`ibex-heap` is a **moving generational copying collector** (`collect_minor` / `collect_major` relocate nursery and old-gen cells and update every root in `VmRoots::reg_stack` across `[0..active_frames]`).
- **Option A (Proposed): Scalar C locals `uint64_t r0..rN` + GC-safepoint spill/reload to `fp->regs[i]` (with liveness filtering).**
  - Each bytecode register lives in a C local `uint64_t r{i}` (and for proven-numeric registers, an unboxed `double d{i}` or `int32_t i{i}`!), letting Clang keep hot loop variables in hardware CPU registers (`xmm`/`d` and GPRs) with ZERO stack memory loads/stores inside hot loops!
  - Before any **GC safepoint** (slow-path call `ibex_slow_*`, `pack_sv` that may allocate a `BoxedDouble`, nursery overflow, or JS call), the AOT function spills **only live potentially-pointer registers** into `fp->regs[i]` and reloads them after the safepoint returns (also refreshing `cage = vm->cage_base`).
  - Pure numeric loops (`m-loop`, `j7-u8-16m`, numeric inner loops of `j1-*`) have **zero GC safepoints**, so `fp->regs` is never touched inside the loop!
  - `VmRoots::visit_roots` traces `fp->regs[0..fp->num_regs]` identically for interpreted and AOT frames — **zero shadow-stack or stackmap machinery required**.
- **Option B: Keep all AOT registers directly in `fp->regs[i]`.**
  - *Pros:* Trivial emitter; always rooted.
  - *Cons:* Every loop iteration aliases memory through `uint64_t *regs`; Clang cannot prove `regs` doesn't alias `cage` without aggressive `restrict` and still reloads across any helper call.
- **Option C: Custom LLVM GC stackmaps / Rust shadow stack.**
  - *Pros:* Avoids explicit spill code.
  - *Cons:* Massive complexity, LLVM-only, breaks C portability.

### Fork 3: Interpreter ↔ AOT Interop & Calling Convention
- **Proposed design:** Extend `FuncExecMeta` (in `abi.rs` and `dispatch_abi.h`) with a nullable native function pointer:
  ```c
  typedef int32_t (*IbexAotFn)(VmState *vm, CallFrame *fp);
  ```
  - When `FuncExecMeta::aot_fn != NULL`:
    - `dispatch.c`'s `L_call` pushes `CallFrame *nxt` as usual, sets `vm->fp = nxt`, invokes `fm->aot_fn(vm, nxt)`, and on `DISPATCH_OK` reads the return value from `vm->ret_val` (or `nxt->regs[0]` / return out-param), restores `fp`, and continues!
    - Inside an AOT function calling another AOT function:
      - **Direct static call** (when callee `fn_id` is statically known and non-escaping, e.g., top-level/module function declarations that are never reassigned): call `ibex_aot_fn_{id}(vm, nxt)` directly — Clang can even **inline small callees (`m-call0..3`)** or pass arguments directly in registers!
      - **Indirect closure call**: inspect `CELL_CLOSURE` -> `fn_id` -> if `fm->aot_fn != NULL`, call `fm->aot_fn(vm, nxt)` directly in C without re-entering `dispatch.c`; otherwise call `ibex_dispatch_frame(vm, nxt)` to run interpreted bytecode!
  - **Module registration:** An AOT-compiled C unit embeds the module's `.ibc` bytes (constants, strings, shapes, exception tables, fallback bytecode) AND exports `ibex_aot_register_module(VmState *vm)` which binds each function's `fm->aot_fn` pointer. Standalone mode (`ibex3c --aot foo.js -o foo_bin`) links the generated `.o` directly with `libibex_vm.a` to produce a single tiny native binary!

### Fork 4: Hot-Path Lowering & Safe Speculative Specializations
What should `ibex-aot` lower aggressively in Phase 1?
1. **Unboxed numeric SSA / loop variables:** For registers known numeric via `.ibc` typed opcodes (`LoadI8`, `LoadConst`, `AddN`, `SubN`, `MulN`, `DivN`, `IncN`, `DecN`, `BitAndI8N`, `IncAndJLessN`, `JLessN`, `JLessEqN`), hoist `double` (or `int32_t` for integer loop counters) directly in C locals and emit native IEEE-754 / integer arithmetic with zero NaN-boxing/unboxing per iteration! Generic relational comparisons use the VM helper for the source operator, preserving left-to-right operand conversion when either operand is an object.
2. **Loop-hoisted TypedArray / `PackedDouble` bounds & pointer guards:** Before a tight loop accessing `ta[i]` (`GetByVal`/`PutByVal` on a loop-invariant receiver), check `(ov & PTAG_MASK) == PTAG_OBJECT && kind == CELL_TYPED_ARRAY && aux == Uint8` once outside the loop (or hoist `data_ptr` + `byte_len` across safe iterations), enabling Clang `-O3` to **auto-vectorize `j7-u8-16m` into AVX2/NEON**!
3. **Inline 4-entry `Pic4` & direct bump-pointer allocation:** Lower `GetById`, `PutById`, `NewObjectWithBuffer`, `NewArray`, `NewArrayWithBuffer`, `NewClosure`, and `NewCell` as inline C fast paths identical to `dispatch.c`, letting Clang specialize constant `slot`, `ic_idx`, `tmpl_id`, `nuv`, and `cap` at compile time!
4. **Deterministic fuel & resumability:**
   - On backward branches and calls, decrement local `uint32_t budget` and call `ibex_aot_refill_budget(vm, fp, &budget)` on zero.
   - *Design question for panel:* Should AOT functions support mid-function **pause/resume (`OutOfFuel`)** via a resume-pc switch table at safepoints, or should `fuel_enabled == true` with finite budget fall back cleanly to the `.ibc` interpreter (while keeping deterministic fuel accounting when paused only at turn/call boundaries or via safepoint switch)?
   - **Proposed:** Emit a lightweight safepoint-ID resume switch **only** when `vm->fuel_enabled` triggers `DISPATCH_OUT_OF_FUEL` (checking a single cold branch on `refill_budget`), OR even simpler: on `DISPATCH_OUT_OF_FUEL` inside AOT, spill all live `r0..rN` to `fp->regs`, set `fp->saved_ip = &fm->code[bc_pc]` (the EXACT `.ibc` bytecode offset!), and return `DISPATCH_OUT_OF_FUEL` so **`resume_with_fuel()` seamlessly resumes in the bytecode interpreter from the exact bytecode PC** (OSR exit to interpreter)! That gives **100% resumable fuel AND zero resume-switch bloat in AOT code**!

## Phased Delivery & Gates

- **Phase A (Core `ibex-aot` crate + CLI + interop):**
  - New workspace crate `crates/ibex-aot/` (`.ibc` -> C99 transpiler for every `.ibc` opcode, liveness-based GC safepoint spilling, unboxed numeric loop lowering, inline PIC/allocation fast paths, OSR-to-interpreter fuel pause/resume, exception handler dispatch via `ibex_slow_find_handler`).
  - `FuncExecMeta::aot_fn` hook in `abi.rs`, `dispatch_abi.h`, `dispatch.c`, and `vm.rs`.
  - `ibex3c --aot <in.js|ts> -o <out_bin>` (and `--emit-c <out.c>` for inspection/iOS Xcode integration).
- **Phase B (Verification & Benchmarks):**
  - **Differential parity:** Run ALL **39/39** tests in `tests/conformance.mjs` in AOT mode against Node, plus `IBEX_GC_STRESS=1` and Clang UBSan on generated AOT C code!
  - **Benchmarks on `expo-build-450a` & `arm64`:** Benchmark `ibex3-aot` alongside `ibex3` (bytecode), Hermes, QuickJS-ng, Bun, and Node across all 21 workloads — targeting **Bun/V8-class throughput** on `j1-*`, `j7-u8-16m`, `m-loop`, `m-call*`, and `j4-schema`, while keeping binary size `< 1.2 MiB` and peak RSS at `ibex3`'s 3–10 MiB level!

### Runtime selection in compiled tests

When an integration suite builds a fresh runtime, link the static library
from Cargo's artifact report for that build. A different target directory
can leave an older library at `target/debug`, even after a successful build.
The [shared test helper](../crates/ibex-aot/tests/util/runtime.rs) accepts
`IBEX_AOT_RT_LIB` only in suites that permit an explicit runtime. The PIC
and object suites always build their own.

Each test process links through its own hard link to that library. Cargo
removes and restores the file on every build, even with nothing to compile,
and some tests start their own binary, which builds again while others link.

## Settled Decisions (Post Blind Panel)

All three blind reviewers (Claude, Gemini, Codex `gpt-6.2-astra`) converged on the same core architecture and surfaced six P0 invariants that bind the implementation:

1. **Backend (Fork 1A — GNU C11 + Clang):** Emit GNU C11 sharing `dispatch_abi.h` verbatim. Compile hot functions with `-O3 -ffp-contract=off -fno-fast-math` (mandatory so arm64 FMA cannot diverge from IEEE-754 JS semantics, plus `-fno-builtin-sin -fno-builtin-cos` so Clang cannot merge the pair into a call that rounds differently) and cold/init code with `-Os -ffp-contract=off`. Use `memcpy` exclusively for cage loads/stores (strict-aliasing clean), explicit finite range checks before any `(int32_t)` cast, and verify a module `.ibc` content hash + ABI version in `ibex_aot_register_module`.
   ABI 7 introduced the compact call, construct, and getter helpers. ABI 8 adds [private number storage bounds](0031.020-record-number-storage.rfc.md#revised-ownership-boundary) to `VmState`. Rebuild AOT modules and their runtime together. The emitter packs the bytecode PC, instruction length, destination, and argument count into one argument. Speculative and framed AOT constructors use the same per-function inline slot capacity as interpreter construction. A speculative constructor rolls back its nursery allocation on bailout before framed execution resumes. Speculative zero-frame leaves and constructors (`fast_leaf.rs`) admit zero-fuel, GC-stress-guarded, unpublished-nursery allocations (`NewObjectWithBuffer`, all-numeric `NewArrayWithBuffer` with `len <= 16`, and zero-argument `GetGlobalById("Array")` `Construct`/`Call0` runtime-guarded against `vm->array_ctor`) alongside own-data `GetGlobalById` loads (monomorphic `Pic4` + dict `mega_get`), rolling back `vm->nursery_ptr` on any bailout without double-retrying `fast_ctor` on fallback; entry-block literal string-concat `Add` is filtered statically, while newly admitted constructors that bail dynamically on untyped string `+` pay a single speculative rollback plus `ibex_aot_compact_construct` instead of `inline_direct_ctor`.
   ABI 9 places those bounds after the extra VM epochs and before the JIT root stack. Reject earlier modules at registration because their VM field offsets differ.
   ABI 10 adds the register entry that compiled functions use to call each other ([LLP 0024 §12.1](0024-closing-the-bun-aot-gap.research.md#121-register-entries)). Runtime entry through `aot_fn` keeps its signature.
   ABI 11 uses the packed compact-call helper at slot 45 across arm64 builds, including
   JIT-less carriers. Rebuild native objects and the runtime together. See
   [LLP 0037.000 §8](0037.000-true-bun-style-aot.rfc.md#8-first-implementation-on-arm64).
   ABI 12 adds the active module's optional row table to the SSA VM layout.
   The 56-byte arm64 Mach-O `IBU2` descriptor counts the row records after
   the function pointer table. ABI 13 reserves shared slots 60 and 61 for
   [string loops](0037.000-true-bun-style-aot.rfc.md#11-messagepack-and-short-strings).
   Keep the same descriptor layout. Rebuild the runtime and all native objects together.
   ABI 15 adds the root area of the compact calling convention to `VmState` ([LLP 0024 §24](0024-closing-the-bun-aot-gap.research.md#24-compact-calling-convention-2026-12-22)).
   ABI 16 pairs each compact position with its [live closure root](0024-closing-the-bun-aot-gap.research.md#245-stack-traces). Rebuild generated code and the runtime together.
   ABI 17 adds shared slot 62, the [method probe](0024-closing-the-bun-aot-gap.research.md#242-property-access) that SSA code uses for a named call.
  ABI 18 replaces `RegExpFastEntry.lit_ptr` with the lazy `automaton` pointer and stores the compact flush callback at the start of the `lean_owner` record ([LLP 0024 §24](0024-closing-the-bun-aot-gap.research.md#24-compact-calling-convention-2026-12-22)). Rebuild generated code and the runtime together.
   A hinted four-argument call can also enter a read-only indexed leaf after checking the live closure, module, compiled entry, stack space and fuel. Inside the leaf, a two-argument method call must resolve to the unbound native Math.min or Math.max with Number operands. Any miss resumes the entire call through the regular frame path. Success charges one JS call entry. Up to eight indexed helpers per module use a separate signature from the three-argument dispatcher.

2. **GC Rooting Invariant (Fork 2A — Complete Frame Materialization at Safepoints):** Before exposing a new frame, copy args and fill `fp->regs[argc..num_regs]` with `ETAG_UNDEFINED`. Inside safepoint-free regions/loops, keep live registers in C scalar locals (`uint64_t r*`, plus unboxed `double` when proven numeric). At **every** safepoint (any slow helper, `pack_sv`, JS call, throw, or `DISPATCH_BUDGET` exit), materialize ALL `r0..r{num_regs-1}` into `fp->regs` (re-boxing numerics via `f64_to_u64` canonical NaN), set `vm->fp = fp` and `vm->cur_ip = &fm->code[bc_pc]`, and reload `cage = vm->cage_base` + live registers + recompute derived pointers on return.
3. **Mixed-Mode Interop & Exception Unwinding (Fork 3):**
   - `FuncExecMeta::aot_fn: Option<IbexAotFn>` where `typedef int32_t (*IbexAotFn)(VmState *vm, CallFrame *fp, uint64_t *out_ret);` (`sizeof(FuncExecMeta)` grows 32 → 40 bytes on 64-bit, locked by static asserts in both `abi.rs` and `dispatch_abi.h`).
   - Dispatch `aot_fn` from both `dispatch.c:L_call` and `vm.rs:enter_closure_inner`.
   - Every AOT → interpreter call saves/restores `vm->entry_fp = nxt` so `L_ret` and `ibex_slow_throw` stop at the AOT boundary (preventing double-execution or skipping live C frames).
   - Add `ibex_slow_find_handler_in_frame(vm, fn_id, bc_pc, &exc_reg)` so each AOT frame handles its own `try/catch` via `goto L_pc_...` or pops only its own frame and returns `DISPATCH_THROW`.
   - Enforce a native AOT recursion guard (`vm->aot_depth >= 256` → `RangeError`) to protect 512 KiB iOS stacks.
4. **Deterministic Resumable Fuel & OSR Exit:** On `DISPATCH_BUDGET`, the pausing AOT frame spills all regs to `fp->regs`, sets `vm->fp = fp`, `vm->cur_ip = &fm->code[resume_bc_pc]`, `vm->paused_regs = fp->regs`, `vm->paused_ics = fm->ics`, `vm->fuel_budget_left = 0`, and returns `DISPATCH_BUDGET`. Outer AOT callers preserve `vm->fp`/`cur_ip`/`paused_*` untouched as `DISPATCH_BUDGET` unwinds, and because every caller populated `nxt->saved_ip` (post-call bytecode PC), `saved_regs`, `saved_ics`, and `dst_reg`, `resume_with_fuel()` seamlessly resumes the full stack in `dispatch.c`.
   - Inline and compact AOT calls forward `Function.prototype.call` on a callable closure of the current module through ordinary frame entry. The frame saves the post-call PC and destination before charging the call, including at depths beyond the generic forwarder’s cutoff. The generic `ibex_aot_call_native_or_hof` helper lacks this continuation and leaves finite-fuel JavaScript forwarding to the slow path.
5. **Sound Specializations (Fork 4):** Never treat opcode names (`AddN`, etc.) as unconditional type proofs—guard `< FIRST_TAG_BITS` or prove via reaching definitions. Always canonicalize NaN via `f64_to_u64`, preserve `-0.0`, avoid signed `int32_t` overflow UB, check `Uint8Array` / `PackedDouble` bounds and aliasing across safepoint-free loop bodies, and chunk counted numeric loops by `min(trip, budget)` so Clang auto-vectorizes while charging exact 1-unit-per-backedge fuel. Inside a chunk, every read of the counter register must see the current iteration. Keep a `-0.0` counter, and a body-written bound that the header does not reload, on the scalar loop.
6. **Interpreter Prerequisite Fixes:** Guard `(int32_t)` range in `pack_sv` (`dispatch_abi.h`) and `L_get_by_val`/`L_put_by_val` (`dispatch.c`), and ensure slow `ibex_slow_to_number` paths in `dispatch.c` call `PREP_SLOW()` + `CHECK_SLOW_STATUS()`.

### Ordered typed reductions

When a numeric register other than the induction variable carries a value
between iterations, omit both forced vectorization and interleaving hints
on the general typed loops. This applies to uniform and mixed element
types. Clang may otherwise group additions into independent partial sums
despite strict floating-point flags. A cancellation can then change the
result with the fuel grant. Leave ordered vectorization to the compiler.
Independent transforms and separately proved exact integer reductions
retain their hints.

Mixed chunks accept `Uint32Array` with `Float64Array` or packed doubles
in either operand order. Use one list of kind pairs for the entry guard
and the switch so an unhandled pair cannot advance the induction variable
or consume fuel. Widen unsigned words directly to double, which represents
every 32-bit word exactly. On a word store, take the low 32 bits with
the scalar loop's JavaScript integer conversion. Keep the byte-range
disjointness check for writes and leave the final iteration to scalar code.

Apply the same ordering to [callback reductions](0037.000-true-bun-style-aot.rfc.md#226-dispatch-on-an-invariant-callback-before-a-typed-reduction).
Dispatching once fixes the function for a slice. Each addition still
consumes the preceding result, including across a pause.

### Budget refill and backing storage

A positive return from `ibex_slow_budget` continues native execution with the same live backing addresses, permissions and lengths. Do not enter guest code, collect, detach or resize a view on that path. Profiler sampling receives a read-only VM reference. A zero return exits the chunk and spills live values for dispatch. Never retain a raw pointer across a pause. See [LLP 0031.011](0031.011-affine-typed-reads.rfc.md#experiment-revision).

For a numeric store at the current length of an extensible packed double array, the interpreter and AOT share the single-element push allocator after checking the prototype, clean epoch and absence of auxiliary properties. It can allocate the first four slots or double a full backing store through 256 slots, recording old-to-young references. Larger growth, GC stress and insufficient nursery space leave the store to the runtime. Limiting growth to doubling avoids repeated one-slot copies for arrays with non-power-of-two capacities.

### Decimal builtin calls

Expanded unary calls can inline the interpreter's short Latin-1 decimal parser after a global `Number` load. A resolved `toFixed` property call can format two decimal places for nonnegative primitive numbers below one million. Both paths require the actual native function ID. Property lookup and getters run normally. After rounding, the JIT-less ARM64 interpreter writes one or two integral digits and both fractional digits directly into a 24-byte inline string when the whole part is below 100. Values near a rounding tie, other digit counts, coercions, GC stress and insufficient nursery space use the ordinary formatter. Neither fast path calls guest code or changes fuel accounting.

### Named native calls

The method name may select one inline probe for an array, function,
regular expression or map. Require the exact cell kind, original prototype,
no own property storage, and a matching synthetic shape and epoch in the
first prototype cache entry. Load the live value before evaluating any
following arguments. A mismatch retains the complete lookup, including
deferred array fill checks. The resolved function still needs its own
guards before any native operation.

For a static method such as `Array.isArray` or `Object.keys`, a native
function's own properties object can supply the live method directly.
Require its current shape and a data slot in the first cache entry.
Use the original lookup for inherited properties and accessors.
Recheck the loaded function before taking a builtin shortcut.

When a unary call through a capture immediately controls a branch,
the compiler can predict `Array.isArray`. Check the live unbound native
and use the shared array test. A proxy still requires the full operation,
including the throw for a revoked proxy. For the one-argument internal
`Object.assign` used before key enumeration, an object passes through
unchanged. Primitives retain the ordinary conversion.

Compact calls use arity-specific native leaf helpers for one through four arguments. The five- and six-argument register entries use the argument-vector native fallback after any named builtin attempt.

After ordinary lookup confirms the unbound native `RegExp.prototype.exec`, an unlimited-fuel call can prove a miss using the runtime’s character masks. Require an ordinary RegExp with its original prototype, no added properties, integer lastIndex, neither global nor sticky flags, and a readable one-byte string. Scan groups of four when only low ASCII matters. A possible match, an uncertain non-ASCII character or any failed guard takes the ordinary call with the resolved callee and original arguments. The probe never updates lastIndex.

A resolved unbound native array push can append an object or string to
packed value storage with spare capacity. In register-only functions with
loops, two such arguments can append together when a nearby pop uses the
same receiver register. This is a code size hint. Check the live clean
prototype epoch, ordinary array prototype, element kind, mutability,
absence of indexed descriptors and exact packing of every argument
before writing. Apply the storage write barrier for one argument.
For a pair, require young or already remembered storage.

In the same loop functions, a resolved unbound native zero-argument pop
can remove a present own element from the end of a mutable packed array
with no indexed descriptors. Read doubles directly and decode tagged
slots before clearing them.
A hole can invoke an inherited getter and takes the ordinary path.
Both operations publish the storage and array lengths after the slot
change. Any failed guard leaves the array untouched for ordinary dispatch.

A call with five to sixteen arguments can try a packed string append before spilling its operands.
First check the entire tuple of tags and alignments, spare capacity, receiver
and prototype. A single copy can then append all slots to young or already
remembered storage. Publish both lengths after the copy. A mixed tuple,
growth or an old buffer needing a barrier goes to the native append helper. Use a nearby `push` property load as a hint and check the resolved unbound native function. Argument expressions run once. The helper checks the receiver, prototype, element storage and available capacity before appending. A miss continues through ordinary dispatch with the original receiver and arguments.

For a primitive string calling `includes` or `indexOf`, or a primitive number calling `toFixed`, use the existing synthetic prototype cache directly. A miss goes straight to the slow lookup. Limit this to names with a corresponding native specialization so unrelated calls do not pay for both primitive tests and the four-entry probe. Keep the epoch check and reload the current property from the holder. Cold sites and functions using out-of-line helpers keep the compact lookup. A one-argument string search can call the bounded Latin-1 search helper directly after checking the actual unbound native function. Arrays, getters, custom methods, conversions and unsupported strings retain the normal fallback.

Expanded and compact calls can use the property name or a nearby callee load to predict a native operation. The emitter checks the actual native function ID and its unbound state after normal property resolution. A string passed to the native `String` constructor returns unchanged. The native `Array.isArray` call uses the runtime's ordinary array check and falls back on a proxy. Numeric `Math.sqrt`, `abs`, `floor`, `ceil`, `trunc`, `exp`, `sin` and `cos` use the resolved function and canonicalize the result with `f64_to_u64`. Use IEEE minimum and maximum for numeric extrema, including negative numbers, NaNs and signed zeros. Prefer compiler intrinsics when supported. The portable comparison checks both operands for NaN and breaks zero ties by sign. Fall back on operands requiring coercion. These successful cases allocate nothing and preserve the ordinary fuel cost. Large frame-backed functions can also try a predicted single-argument array `push` before preparing the next frame. Check the actual unbound function after evaluating the argument and reuse the original receiver. The native append helper checks array storage, the prototype epoch and available nursery space and performs the write barrier. A failed check must leave the append to ordinary dispatch. Keep the original argument registers and resume point for every miss.

### Enumerated keys

An indexed load immediately followed by `key in receiver` can use the enumeration cache for a positive membership result. Check the actual array and its packed storage bounds. The string at the requested index must match the cached own key at the same index for the receiver’s current nonzero ordinary-object shape. Any miss executes both original instructions. Recheck on each iteration because the body can delete a property or replace the receiver. A nearby membership check also predicts a string subscript in a loop. A predicted read still checks both value tags and the dynamic property cache before use. Known numeric indices keep the typed array path.

When the same membership check begins a [guarded own-property read](0037.000-true-bun-style-aot.rfc.md#one-proof-per-enumerated-property), give the longer sequence priority. Jumping past the membership check would also jump past its checks for the live methods and field. Reconsider the source shape and key after every callback.

### Literal dispatch

For four or more forward strict comparisons against short nonempty ASCII literals, follow the unequal edge while the key and literal registers stay the same. A cached chain can dispatch inline one-byte strings by length and first byte. Compare remaining bytes within each bucket in source order. Restore the loaded literal register for the selected edge, including the last miss. Keep the ordinary bytecode sequence for cold literal caches, other representations, nonstrings and independent entries into the chain. Never skip a backward edge or a potentially allocating literal load.

The unequal edge may reload the key from the same private data slot before the next comparison. Require the initial load to fall through into the dispatch with no other incoming edge. Each repeated load must use the same object register, atom, slot and destination. The literal register must be distinct from the object and key. This keeps getters and arbitrary property reads on the ordinary path.

A switch inside a loop can also compare a string with live captured bindings. Follow four to twenty-four consecutive forward strict comparisons with distinct key, capture and value registers and no incoming edge inside the chain. Read each capture at the point of use, in source order. Accept a verified cell load or a present string at index zero of a packed value array without indexed properties. Compare identity first, then UTF-16 length and full string equality. Restore the exact capture and loaded string on the selected edge, including a final miss. Any failed guard can restart the original chain because the successful prefix ran no guest code. This leaves accessors, holes and nonstring cases to the ordinary instructions and observes mutations from earlier callbacks.

### Absent discriminants

A register entry may return `undefined` before filling the callee frame when every strict comparison on the forward path must fail. Follow one to four reads of the same named field of the sole parameter, each followed by a captured label and a forward unequal branch, ending at `RetUndef`. Keep the argument and capture registers intact and both temporary registers distinct. Exclude handlers, index names and `length`.

The first read must have a live negative cache entry for the current prototype epoch and the receiver's synthetic shape. Accept primitive strings and arrays with the standard prototype, no property table, no indexed properties and no deferred lookup. Read each live string label in order from a verified cell or a present slot zero of a packed array as in literal dispatch. No intervening operation can call guest code, throw, allocate or pause. A failed guard restarts the original body before any effects.

Keep the ordinary closure and module check, stack and depth limits, entry charge and caller cleanup. A short fuel slice takes the existing slow entry. All exits that can pause or throw retain the ordinary frame.

### String code units

A one-argument `charCodeAt` call can run in a speculative leaf when the receiver is a primitive string and the cached prototype slot still holds the unbound native method. Use the same epoch and holder checks for inline and overflow slots. Read only a validated string view and check numeric bounds before converting the index. On a miss, bail from the leaf before any observable effects and let the ordinary call resolve the method and perform coercion. Ordinary AOT calls use the same guarded read.

When a single-argument predicate consumes an indexed string read and the temporary dies at the call, the emitter may evaluate the predicate on the UTF-16 unit directly. Require an exact in-bounds numeric index, the expected closure and module, its installed AOT entry, room for its actual frame and enough fuel to charge the call without a pause. The predicate must first read `charCodeAt(0)` and then use only integer comparisons and forward boolean branches. Track the representation of every live register at each join. Reject incompatible inputs and any path that can return a non-boolean. If any guard fails, execute the original read and call in order.

### ASCII prefix loops

At a verified `charCodeAt(index++)` loop, the C11 emitter can batch the branch that tests for an ASCII code unit and increments a counter or writes the character to a fixed byte array. Recheck the live string method, numeric cursors, storage and bounds before processing a run. A callback, non-ASCII code unit, shared or resizable storage, or insufficient fuel takes the ordinary path. Only the two updated cursors may escape the skipped instructions. Charge the intervening backedges and return to the original comparison before any refill.

The ARM64 interpreter uses the same checked helper at a taken backward comparison. Require each temporary to be separate from the two cursors, the bound, the string and any destination array. Reserve the last matching unit for ordinary execution so even a live temporary is correct at the next pause. Each additional iteration consumes one tick. The C11 emitter can process that last unit when it proves the temporaries dead.

A second ARM64 path handles text escaping. At a string length read, check that the loop tests `i < s.length` and calls the live native `s.charCodeAt(i)` on the true branch. A sequence of strict comparisons against ASCII constants must fall through directly or via forward jumps to an in-place increment of `i` by one. A short backward jump after the increment must return to that same length read. Only a primitive string and an exact, nonnegative index qualify. The length and code-unit registers must be separate from the string and index.

Read at most 256 Latin-1 or UTF-16 code units and stop before the first matching case. Publish the final code unit and next index before the length read for the next comparison. This order also works when the code unit and length share a register. Charge one tick per completed iteration and reserve the last tick for the ordinary interpreter. A missing cache entry, replaced method or insufficient fuel leaves the loop unchanged.

For a byte decoder that appends ASCII values to a JavaScript array, the emitter may append up to 16 values in one native push. Verify the numeric cursors, fixed unsigned byte view, accessible bounds, current push method, and numeric flush threshold. Stop before the first non-ASCII byte or an iteration that would flush. The ordinary latch handles the final check, and the skipped taken backedges consume their usual fuel. Require distinct persistent operands and dead temporary results at the latch.

### Byte edit distance rows

The [shared row helper](../crates/ibex-vm/src/dispatch_edit_distance.h) serves
generated C11 and [arm64 Mach-O SSA](0037.000-true-bun-style-aot.rfc.md#9-entering-native-loops-from-bytecode).
SSA records the function, comparison PC, eight registers and two cache indices
in 20 bytes. Bind at most one row per function, only for bytecode matching the
linked unit exactly. Changed bytecode cannot supply records. Modules with any
rows allocate a dense table of 20 bytes per function. Switch and restore it
with the active module. The interpreter tries the row only on the taken
comparison at the recorded header and rechecks that comparison after progress.

For a unit-cost edit-distance row, the compiler and interpreter share a matcher in `ibex-bc`. It traces the three operands of `Math.min` to the diagonal, upper and left matrix entries. It checks the character comparison, the destination, the conditional running minimum and the unit column increment. All temporary expressions must belong to that calculation. The matcher accepts register copies and repeated index calculations. Both callers check that each property cache belongs to just one site.

The C11 emitter requires all temporary results to be dead at the next header, including along exception paths. The JIT-less ARM64 interpreter instead reserves one column to execute normally. Each character through that column must have a cached ASCII string so execution cannot pause partway through restoring the temporaries. Reject a copy that carries a temporary across iterations. A surrounding handler is safe because all throwing cases resume at the original instructions.

The chunk requires a fixed writable Uint8Array, in-bounds integral row and column offsets, flat Latin-1 character data and own data-property caches that still resolve to the native `Math.min`. It preserves sequential reads for overlapping matrix rows, rejects overlapping string reads and matrix writes, and compares the untruncated cost before carrying the minimum. It charges one backedge per completed column, up to 256 at a time, leaving the last fuel unit to ordinary bytecode. A failed guard or GC stress leaves the column, minimum and matrix untouched.

### Enumerable record comparisons

AOT can count differences between two records when the bytecode collects both key lists, compares corresponding values by strict equality, then counts keys missing from the second record. Both loops may skip the same literal key. The compiler checks data flow, exits and live registers before omitting the temporary arrays. The runtime checks the live enumeration builtin, ordinary data-field reads, an identical shape and its cached enumerable own string keys. The cache holds at most 16 keys. A successful scan commits the numeric counter and charges the original taken backedges. A guard miss, low nursery headroom, GC stress or a fuel boundary resumes the ordinary instructions with the original counter, so enumeration hooks, getters, exceptions and pauses occur in order.

The JIT-less ARM64 interpreter uses the same bytecode recognizer and C comparison. During lazy verification it considers ordinary functions of 80 to 1,024 bytes with no handlers, distinct cache sites, a membership test and two indexed walks. Only the comparison metadata survives verification. The interpreter runs the first method and argument lookups normally. At the native call, check the exact return PC and require the actual argument to match the current data field. A getter may have replaced the field or method during evaluation. Verify the next collection against the live global and method caches. On any miss, execute the original call with its already evaluated argument.

The same interpreter can copy enumerable fields into an empty young object. It shares the [ordered walk proof](0032.003-method-getter-inlining-loop-precision-and-osr.rfc.md#23-selective-same-frame-loop-header-osr-cratesibex-ssasrcosrrs-dispatch_fast_w26c-dispatchc) with the baseline compiler. Check the live, unbound `Object.keys` and the array iteration epoch, or the `for…in` cache and the current unbound `hasOwnProperty.call` pair. Match the actual argument to the source. Resolve exclusions from current string roots. A selected literal key may instead supply a separate live result.

Only consider up to 16 cached keys, distinct objects, a standard destination prototype and sufficient room for the original key array and all numeric boxes. Require each retained source slot to be present own data and each destination transition to be an inline addition from the current dynamic property cache. Confirm the entire sequence before the first write. Clear the [private number interval](0031.020-record-number-storage.rfc.md#revised-ownership-boundary) before duplicating raw slots. No GC, invocation or poll can occur between validation and commit.

The interpreter can also recognize a terminal shallow equality test. Require two key lists, a length check and a forward loop that returns false on a missing own key or a failed `Object.is` comparison. Only constant returns may follow the exits. Prove that the key list and index survive each iteration and that the loop leaves both inputs and predicates intact. At the first resolved `Object.keys` call, verify the second collection and the live, unbound ownership and equality methods. Walk the first object's keys in order and probe both own data slots by name. The objects can have different slot orders. Preserve signed zeros and treat NaNs as equal. On a miss, discard the partial result and execute the original first call.

The macOS ARM64 JIT also uses this proof for two field sources. The compiler supplies register and cache indices, the method atom, an optional excluded string and the number of fused backedges. The shared scan reads all objects through the current VM and frame. It retains no heap pointers across calls. See [LLP 0032.003 §2.3](0032.003-method-getter-inlining-loop-precision-and-osr.rfc.md#23-selective-same-frame-loop-header-osr-cratesibex-ssasrcosrrs-dispatch_fast_w26c-dispatchc).

The [register liveness analysis](../crates/ibex-bc/src/liveness.rs) and [comparison proof](../crates/ibex-bc/src/record_diff.rs) live with the bytecode decoder so the ARM64 interpreter can use them without linking a compiler. In builds without a JIT on macOS, iOS and Android, a taken forward strict equality branch can enter the scan. Verification looks for two consecutive compact calls on field values in an ordinary function of 80 to 512 bytes. Require separate cache sites and exclude exception handlers and implicit rest argument reads. Run liveness only after finding the calls and branch.

The [interpreter](../crates/ibex-vm/src/record_diff.rs) records the entry offset, byte length, counter register and one-based excluded string index in four bytes. Zero means no excluded key. The function tag records how many of the two loops fuse the increment and backedge. A fused loop over a nonempty record takes one fewer backedge. Dispatch checks the exact entry and reads the remaining operands from the verified calls. A miss runs the first global lookup as usual.

### Captured string appends

A compiled indexed loop can pass consecutive packed array elements to a method that appends its string argument to a captured string. Resolve an own data-property cache entry and check the live closure, module, installed entry and upvalue cell. Each successful call and backedge costs two ticks. Stop before a fuel boundary, a missing element, a coercion or an allocation that needs the collector. Publish the completed prefix with the ordinary write barrier and resume at the original loop header. The skipped scratch registers must be dead at that header.

If the accumulator is the active [external append tip](0007.015-wave13-macro-fastpaths.rfc.md), consecutive inline chunks can share a single fresh result header. Check the external ID, handle, used bytes, width, capacity and nursery room first. Inline sources cannot alias the destination. Never modify a published string header. Stop before any chunk that needs widening of the accumulated text, a different representation or a larger buffer. Finish the successful prefix before handling the next chunk normally.

An inline accumulator can start a run in unused nursery bytes. Copy
inline elements until the next complete string would exceed the available
space or the inline payload limit of 16 KiB less 32 bytes. On the first
two-byte input, widen the unpublished prefix backwards. A one-byte
accumulator can use a single byte cursor for consecutive inline pieces
whose byte and code-unit lengths match. This also applies to an external
append tip, up to both its byte capacity and the string length limit.
Write the new
header and advance the nursery pointer only for a nonempty addition.
Limit each run to 2,048 elements and the available backedge and call
budget. Indexed descriptors, holes and observable conversions retain the
original reads and calls.

### Typed array filters

Report each selected filter as `typed_array_filter` and count it against the three chunks per function. A bottom-tested numeric filter can run its forward branches on unboxed numbers after checking numeric inputs and fixed, non-shared typed array views. Use resolved view lengths and element kinds for each access. Emit one guarded specialization for Uint32 and Float64 accesses and a shared version for all supported numeric views. Reads may alias the output. Preserve their order and perform the sole output store only after all guards for that iteration pass. Only scratch registers may change before the store. Advance the output cursor on a store and charge one tick per taken backedge. Leave the final iteration, the last fuel unit and any failed iteration to ordinary bytecode.

### Private literal fields

For a fresh object with a [known template layout](#literal-initialization-and-string-addition), AOT can read and write existing data fields at fixed offsets while the allocating register remains its only reference. At a join every predecessor must prove the same template. Drop the proof on a backward edge, overwrite, alias, escape, unrecognized use or implicit frame argument access. Begin each exception handler with no known layouts and skip alternate-entry functions. Recompute the address from the live register after any safepoint. Both initial slot writes and later named stores use the same packing and write barrier. Keep the receiver live on entry to the boxing helper so it can reload a moved object from the frame, with the original PC for slow allocation. Once the object escapes, subsequent accesses use ordinary property lookup.

On fallthrough from a forward strict comparison with a string literal, reuse the private field value if the next read names the same receiver, field, slot and destination. The comparison keeps the value live through literal resolution, so a moving collection updates it. Reject any alternate entry after the first read or any intervening write to the receiver or result.

### Typed suffixes

For a final straight-line block ending in a return, the [AOT emitter](../crates/ibex-aot/src/typed_suffix.rs) can combine at least eight indexed reads and writes with numeric operations. Scan back at most 384 instructions, stopping at a jump target or unsupported operation. Start at a read. Limit the region to four receiver registers, eight numeric inputs and 64 scalar temporaries. Exclude loops, handlers, generators, async functions and resumed entries.

Decode captured inputs before the first guard. If multiple fast paths start here, decode through the furthest instruction any of them consumes. A shorter alternative cannot narrow that range. Each receiver must retain its entry value through its last access. Verify all scalar inputs as numbers and resolve each fixed Float64 view once through the typed-array hoist helper. Require write access for any destination. Check the greatest constant index against both the view length and the available bytes after the view offset. A miss or GC stress runs the original instructions from the first read, before any effect.

If the block has a computed subscript, require all reads to precede all writes and at most 16 stores. Check each subscript against the accessible length before casting and require an exact unsigned round trip. Save the address index and numeric value of each pending store in locals, since the guest can reuse either register. Perform all stores in source order only after checking the last subscript. A late miss can replay the entire block without repeating a write. A block with only constant indices can read after writing because every access has already been checked.

Keep the arithmetic in doubles and canonicalize NaNs at loads, stores and numeric returns. Preserve the order of accesses even across distinct receivers, since two views may overlap. After the guards there are no callbacks, allocations, exits or fuel charges before the return. Both frame-backed and scalar code return directly with the current budget.

An interior block immediately before a `Call` can use the same guards for a read-only sequence of at most 96 instructions ending in a computed load. This can occur inside a loop. Reject a call that is itself a jump target so the shortcut cannot bypass loop entry resets. Trace subscript dependencies backwards to select Uint32 for views supplying indices and Float64 for data. Check those kinds at entry. A store, jump target or unsupported operation ends the backwards scan. Prefer a return suffix when available and emit at most one region per function.

Keep results private through the last subscript check. A move from an unchanged input or an undefined receiver can be saved as a boxed call argument if the block never reads or overwrites its destination again. Publish every written register on success and rejoin before the ordinary call, including its capture decoding, fuel charge, exception handling and reloads. A miss starts at the first ordinary load. Recheck the views on each visit because even a single intervening call can change them.

In functions with loops, consider a block ending immediately before a branch after trying the return and call cases. This block may contain up to 96 instructions starting at a read. Require a computed subscript, at least eight loads, and two to sixteen stores. All loads must precede all stores. A jump target can start the block but cannot occur inside it or at the branch.

Read-only inputs may also be ordinary packed double arrays. Check the receiver kind, exclude indexed properties and auxiliary property storage, require a backing store and bound indices by both logical and storage lengths. Keep destinations on fixed writable Float64 views. Save store values and indices privately through the last check, apply stores in bytecode order and publish every written numeric register. Rejoin before the ordinary branch and its jump-site cache resets. A jump can enter another loop that must discard its previous views. The original test, backedge charge, pause and register spills still run. Resolve the inputs again on every visit.

### Indexed buffer walks

For a constant subscript (`GetByIdx`), keep the ordinary dense array load first. When the receiver is a typed array and the index fits the header length, ask the same compact helper as a dynamic subscript to validate the current view and backing buffer and load the value. The header alone never authorizes a read. Misses keep the ordinary lookup at the original instruction. Sharing the helper avoids copying all element conversions into every constant access.

A read-only loop can carry an index loaded from one typed array into the next iteration and use other arrays for data. The AOT compiler considers headers with one backedge and up to 80 instructions. It follows forward paths of supported numeric operations that reach that backedge. A preceding straight-line block of up to 32 instructions can initialize the walk using the same guarded views. Each array and native callee must stay in its original input register throughout the selected code.

Entry verifies numeric inputs and uses the typed-array hoist resolver to check the backing buffer, element kind and accessible length. Backward dataflow identifies loop arrays supplying subscripts. Guard those arrays as signed or unsigned 32-bit indices and other loop arrays as Float64 data. Arrays used only in the prefix can retain any numeric kind supported by the resolver. Every load checks that the subscript is integral and in bounds. The only call in the region is a live native `Math.pow` with numeric arguments and exponent two. It uses the runtime’s multiplication with FP contraction disabled. Cold branches, other callees, unsupported storage and GC stress run through the ordinary code.

The [walk emitter](../crates/ibex-aot/src/indexed_walk.rs) keeps a signed 64-bit copy of a loaded index. At the header require a Number in the combined Int32 and Uint32 range that round-trips bit for bit, excluding negative zero. Prove the same fact at the backedge or recheck before committing. At forward joins retain only facts true on every incoming path, widening their ranges to cover all alternatives. In-bounds loads establish nonnegative subscripts. A single unsigned bounds comparison rejects negative signed indices as well as indices beyond the view.

Keep the low 32 bits alongside each exact integer. A loaded word supplies those bits directly for the next index load. Its signed or unsigned interpretation supplies the full integer for checks and guest values. Check that full integer against the view length **before** using the low bits as an offset. For example, doubling 2³¹ gives a low word of zero but must miss every view. Use integer comparisons only when all operands are exact on every incoming path.

Propagate exact integers through copies, addition, subtraction and multiplication by a positive integer constant only within the inclusive range from −2⁵³ to 2⁵³. Use integer remainder only for nonnegative dividends and positive divisors. These rules exclude operations that could produce negative zero. Keep ordinary double arithmetic wherever the proof ends. Preserve the numeric value for exits, returns and the next header.

Prefix results become visible together at the original loop header. The compiler saves live numeric values after each taken backedge. A side exit or a failed guard within an iteration restores the last completed header and executes the unfinished iteration normally. A forward return can use its current numeric result directly. A return of a lazily decoded capture must replay the final iteration so the normal return loads it. Skip a walk whose prefix would use such a capture before decoding it. Each chunk pays once per completed backedge, runs up to 256 turns and reserves the last fuel unit for the ordinary pause/callback path.

A walk with writes can use a single view and a copied index. Require ordinary entry without handlers, async or generator state. Start at the header without a prefix and exclude calls and lazily decoded inputs. Require one to four indexed stores in a straight-line tail. All reads precede the first store. No jump can enter the middle of that tail and only the final backedge can branch out of it.

Resolve destinations with write access. Save each checked index and numeric value before the guest reuses either register. Apply the same full-width bounds check to an exact store key. For guarded Int32 and Uint32 destinations stage the low 32 bits of an exact value or use the ordinary ToInt32 conversion. Keep the canonical Number for Float64 stores. Finish all checks, including those on the next header's index, before applying any write. A taken backedge commits the stores in bytecode order and pays one tick. Overlapping views are valid because every read is complete and the next turn sees every committed write. If the final branch falls through after staging stores, replay that unpaid turn in ordinary code so it performs its writes exactly once. A return before the first store can still use the current result directly.

The [caller](../crates/ibex-aot/src/indexed_walk/caller.rs) can keep these views across repeated two- or three-argument calls. Require a staged walk at child PC zero, with only arguments live there, no captures or argument introspection, and a numeric return before the store tail. A predicted target selects the code. Check the live closure, module, function id, compiled entry, register count, frame capacity and depth before using it. This site uses ordinary framed dispatch even if the caller otherwise uses compact loop calls.

Treat a successful child return as the next recovery point. Compute the caller suffix, taken counted backedge and next prefix in private numeric registers, with at most 32 operations around the call. Allow arithmetic, copies and checked reads of the same views. Keep the callee and array registers unchanged. If any check fails, or the branch falls through, continue after the completed call. Otherwise publish the caller changes and charge one tick for its backedge. Stop after 256 calls or before a refill.

The [integer caller proof](../crates/ibex-aot/src/indexed_walk/caller/exact.rs) keeps the counted induction variable and one child subscript in integers. Check nonnegative Int32 seeds, including the actual subscript at the first call. Require an invariant bound and prove the next prefix exact as above. A bitwise AND with a nonnegative Int32 mask needs only the low bits of an exact integer. Require the final subscript to be nonnegative Int32 and unchanged in the suffix. If the child starts by indexing a word view and has one Float64 companion, guard equal lengths so the C compiler can merge redundant checks. Any failed entry guard keeps the original numeric continuation.

When every child return gives the current index and no code before the store tail redefines it, a single direct addition may carry an integer total. Check an integral seed within ±2⁵² by bitwise round trip. At most 256 additions of a signed or unsigned word remain exact. Otherwise an unaliased final addition may carry a private double, preserving the original order. Materialize the pre-suffix total for both partial child exits and completed calls. Staged walks can load checked Float64 elements into private doubles directly. Canonicalize NaNs before publishing tagged values or committing Float64 stores.

A selected repeated walk takes precedence over the single-call register entry. Each child entry also costs one tick. On a partial child exit, pass the saved header arguments to ordinary frame setup, preserving the caller's registers at that call. Refund just the entry tick that frame setup will charge again. The child resumes at PC zero with its prior writes and backedge charges intact. No cached pointer crosses a pause, callback or ordinary call.

### Indexed array loops

The interpreter and AOT [recognize](../crates/ibex-bc/src/nullish_walk.rs) indexed loops that skip an absent entry. The active path may first check for a null state and may compare an undefined result to a non-undefined sentinel. Prove that each skipped iteration reaches a unit increment and exactly one backedge without a call or store. [Scan](../crates/ibex-vm/src/dispatch_nullish.h) at most 64 own tagged elements at a time. Recheck the bound array, the length of each backing store and the sentinel on entry. Stop at a hole, descriptor, callback or the last fuel unit. AOT requires dead scratch registers at the header. The interpreter can enter the comparison directly, so it checks the live length and publishes the final scratch values in order, including the refreshed length.
For a fixed-index overwrite check the tagged representation, both lengths,
the existing non-hole element and the absence of indexed descriptors or
freezing. Object replacements retain the backing store's write barrier.
Known non-pointer immediates can be packed directly here or in a capture
cell. Preserve negative zero and all values requiring boxing on the usual
store path. A hole still requires the prototype lookup.

Numeric array loops with forward branches and data-dependent keys run as [loops on unboxed registers](./0024-closing-the-bun-aot-gap.research.md#19-loops-on-unboxed-registers-2026-12-19).

The interpreter and AOT share the [matcher](../crates/ibex-bc/src/interval_search.rs) and [loop](../crates/ibex-vm/src/dispatch_interval.h) for a read-only interval search. Test adjacent packed-double entries and narrow integer endpoints by a signed midpoint. Check the branch destinations, distinct inputs and effective length for both reads. Leave negative zero to ordinary execution. AOT requires dead intermediate registers at the backedge and exit. The interpreter writes them in instruction order so even a live midpoint survives either exit. Publish the endpoints after each chunk, charge one backward branch per iteration including an early match, and leave the last unit of fuel for the original branch.

### Indexed integer views

An unboxed loop can open a fixed `Int32Array` or `Uint32Array` for output when the view is invariant and no element load uses its open local, even through a copied register. Leave integer reads to the [indexed buffer walks](#indexed-buffer-walks) or ordinary execution. Require a writable, unshared, non-resizable live backing store and a matching external pointer table entry. Bound every store by both the view length and the remaining bytes after the offset.

Store the low 32 bits of an exact integer or use JavaScript `ToInt32` for a double. Both views write the same bytes. Preserve branch, store and fuel order even for overlapping views. A failed check resumes at the unfinished instruction, preserving earlier stores. Discard the open views at a pause.

### Literal initialization and string addition

A literal that copies a contiguous prefix of at least three properties from one object can reuse the packed values. When source keys match the destination template in order, one comparison with its ready shape proves all copied slots. Require an ordinary object, enough inline capacity and a template of at most 32 distinct ordinary ASCII keys. Otherwise check every own-inline cache against the current header and expected slot before allocation. Reject boxed doubles, which may be updated in place. A read can also save its value to another register before the store. Neither destination may overwrite the source or new object. Restore each live register from its last copied slot after successful allocation. The skipped instructions must have no other entry. Reset cached headers on success. A miss runs the original allocation and reads in order.

Try this single-source copy before the [general record plan](0037.000-true-bun-style-aot.rfc.md#74-recover-a-partially-initialized-record-before-an-observable-read). A failed layout or packing check leaves every original read in place. Records with mixed inputs can still publish a completed prefix before a getter.

Single-element literals and empty literals whose first use looks up
`push` can start with four tagged slots. This is a storage choice only.
Initialize the slots to empty and publish an ordinary zero-length array
before evaluating the element. Keep all method lookups, numeric boxing,
mutation and collection on the existing array paths. A failed nursery
reservation uses the ordinary allocating helper.

Expanded AOT code can initialize up to eight consecutive own slots while allocating a fresh template object. Require a ready template, sufficient inline capacity and nursery space, and values that pack without allocation. For both prefix paths, check the runtime inline capacity against the template entry count rounded up to a minimum of four before allocating. This lets LLVM determine the remaining copy size and eliminate an empty copy. Copy the remaining template slots, including constants. On a miss, execute the original allocation and stores. The destination register cannot supply a field value.

For a small array literal beginning with a cached own data property, an initial non-number would immediately replace the double storage. Allocate the ordinary four-slot packed storage and the array together when two to four consecutive pushes can pack without allocation. Require an ordinary receiver, no separate entry into the group, no reference to the pending array and room for both nursery cells. Initialize all slots before publishing the array, preserve the property result and invalidate cached headers. Getters, numeric first elements, GC stress and guard misses use the original instructions. Subsequent mutation, growth and tracing use the existing array representation.

For two additions separated by a string literal load, copy the three operands into a single nursery string when they are flat Latin-1, the literal is resolved, and their combined length is at most 256 code units. Preserve the literal register as well as the sum. Both paths leave branch targets, instruction order on fallback and fuel accounting intact, and use ordinary execution under GC stress.

An effect-free straight-line function returning a literal followed by
at least two numeric interpolations can build a single inline string.
The accumulator must be private until return. Guard every numeric input,
data-property read and unbound Math callee at its original site. Accept
only signed 32-bit integral substitutions and one-byte literals with a
combined upper bound of 128 bytes. Format negative zero as zero. Check
space before writing any bytes beyond the nursery cursor and advance
it only after the final guard. No calls into JavaScript, allocations or
safepoints intervene. On a miss, retry with the untouched entry arguments.

When exactly one operand is a string after both primitive conversions,
[format only the other operand](../crates/ibex-vm/src/coerce.rs). The
shared addition helper formerly converted both operands to Rust text
on a mixed slow path. Adding a number could change an isolated UTF-16
surrogate into U+FFFD. Preserve the original string's code units and
width in either position. Reacquire it from its root after conversion
and release the borrowed view before allocating. Keep the existing
integer and narrow string path. A symbol still throws after the two
primitive conversions in source order.

The [VM tests](../crates/ibex-vm/tests/es2024_t262_regressions.rs)
cover slices, external strings, both operand orders and coercion.
The [linked test](../crates/ibex-aot/tests/aot_integration/text_loops.rs)
checks code units after a loop and under short grants. A diagnostic
on Mac arm64 and Linux x86-64 also compared all hard and stepped
limits from 1 to 356, with and without collection stress, against
the empty native table. All 1,424 comparisons passed per host.

### Map value filters

Expanded AOT code may skip a prefix of a `Map.values()` loop when each value has the same cached own inline data slot and its flat Latin-1 string is unequal to the loop’s comparison operand. Require the builtin iterator and next method, the current entries cell, and a strict inequality branch back to the same iterator step. Enter the batch from the taken rejection branch so a matching item continues directly into the loop body. Stop at the first match, tombstone, unsupported value, changed storage or fuel boundary. Publish the last rejected item and field, advance the logical cursor, and charge one backedge per rejection. The ordinary step owns completion, getters, fallback, and pausing.

### Recursive object literals

A recursive literal builder can reserve one nursery range when every child receives
the same string and a depth decreased by one. Follow register definitions in both
arms. Require each cached global read to find the running closure in an own data
slot. Check the module, stack space and fuel before skipping any calls. Leave the
last fuel unit to ordinary execution so it can pause at the original call site.

Build at most 256 leaves, then write parents in level order using the child stride.
Every record and small-integer array gets distinct storage. Only immutable strings
can be shared. Exclude external left operands that can append in place. If a probe
allocated strings before a miss, invalidate the weak concatenation cache before
restoring the nursery cursor. The reserved range needs no collection or calls
during initialization. Return the root only when complete.

### Adaptive nursery

Standalone `--aot` binaries set `VmConfig::adaptive_nursery`. The heap then reserves address space for a nursery of one eighth of the heap cap, at most 32 MiB, and starts at the usual 4 MiB. After three minor collections that started with the nursery at least half full and each promoted less than an eighth of it but at least 48 KiB, the nursery doubles. Fewer collections give short-lived objects more time to die before they are copied, and fewer dead objects reach the old space. Copying less than 48 KiB is already cheap, and a larger nursery would only cost memory and cache misses. A minor collection that promotes half of the nursery or more returns it to 4 MiB and releases the pages above. So does a major collection. A restored snapshot also starts at 4 MiB but releases no pages.

Write barriers, generation checks and cache sweeps test the whole reservation, because a minor collection can shrink the nursery before the VM drops its pointers to the part above. Bump allocation tests the current end. The JIT's reservation works the same way (LLP 0029 §3.5). That policy grows on moderate survival and is separate. The cutoff for large cells stays at a quarter of 4 MiB. Both old spaces keep their sizes, and the unused part of the reservation is never touched. A change from low to high survival makes one collection copy up to the grown nursery, so the longest pause grows with it. On an M4 Pro a program that first drops and then keeps its objects saw its longest minor pause go from 2.2 to 7.9 ms with a 32 MiB nursery and from 3.4 to 16.3 ms with 64 MiB, which is why the limit is 32 MiB. The `ibex3c --aot-size` runtime, the interpreter CLI, embedders and hardened cages keep the fixed nursery, and so does a heap cap near 2 GiB, where the cage has no room for the reservation. Standalone `--aot-leaves-only` binaries share the AOT runtime and its adaptive nursery. Snapshots need the same setting on save and restore.

### Direct windows

A program that builds large structures keeps nearly everything it allocates, and copying the nursery then only costs time. When a minor collection of at least 512 KiB promotes three quarters of it or more, the allocation cursor of an adaptive heap moves to the end of the old space for one window of 4 MiB. Cells born there are old at once. Nothing is young in the meantime, so no barrier fires, and a full window is simply kept. Then the first 1 MiB of the nursery takes a new sample. Each sample that agrees doubles the number of windows up to the next one, and the first that does not ends the mode. A run never covers more than a sixteenth of the old space or a quarter of what is left of it, so a program that changes its behavior leaves at most that much garbage for the next major collection. A major collection closes the window. GC stress and a host arena exclude the mode.

### Retired old space

A major collection copies the live cells to the other half of the old space and used to return the pages of the half it left. A program that collects again soon touches all of them again, one page fault each. An adaptive heap keeps them while major collections start less than a second apart, and a fuel refill returns them once a second has passed. Each major collection also returns the pages of the space it leaves that the last cycle did not reach again, so what is kept follows the program down and never stays at an earlier peak. Returning all of them every second instead cost Splay 6%: its majors then fault the pages in again. The reclaim after 250 ms without work returns them as well, with a major collection only when new allocations wait for one. Restoring a heap image first returns them, since the image may land in those pages. Debug builds and GC stress keep pages by the same rules, but poison what they would return.

### Tiled numeric stencils

[The grid emitter](../crates/ibex-aot/src/loop_opt_grid.rs) recognizes a pair of ascending inclusive loops over ordinary packed doubles. The row, height, width and pitch must be positive exact integers through 2³¹−1. The pitch must accommodate the interior width and both border columns. Prove the bottom neighbour of the last column in 64 bits against each logical and storage length. Check every scalar, require a writable destination and exclude shared destination storage and typed views. Inputs may alias each other.

Symbolic execution tracks row and column offsets, the left value and the numeric expression in bytecode order. At a backedge each cursor read before definition must advance one column, and the next left value must be exactly the single stored result. The inner counter advances once. The only modified register live at the outer header can be the row. Reject effects, handlers, extra stores, diagonal neighbours and reads after the store. A failed proof executes ordinary code before any writes.

Within each tile, visit columns in ascending order and rows within each column from top to bottom. West and north have already been updated, east and south are untouched, and the fixed border is never written. These are the same dependencies as in row order. Carry west separately for each row and forward the new north value to the row below. Other arrays are read only at the current position. Keep the arithmetic order and canonicalize NaN stores.

Use eight-row tiles followed by at most one four-row tile. For the first multiplication with an invariant left operand, a numeric equality guard lets the eight-row loop use the constant 1 when that operand equals 1. Keep the general arithmetic for other values and the four-row tail.

Limit complete tiles to `(budget - 1) / (width + 1)` rows. Round down to a multiple of four before checking the bottom neighbour. Each row charges the inner backedges and one outer backedge. No tile can encounter a refill, allocation, interruption point or bailout after its first store. Commit the next row and fall through to the original header for the final test, remainder or pause. A resumed invocation rechecks the guards. No pointer survives dispatch.

### Inline Direct `instanceof` Probe (2026-12-14)

When `use_ool_helpers` is false, AOT `DecodedOp::InstanceOf` (`crates/ibex-aot/src/emit.rs`) tries `aot_instanceof_direct` (`crates/ibex-vm/src/dispatch_aot_inline.h`) before calling `ibex_rt_instanceof_fast`. It accepts only a `CELL_CLOSURE` whose `[[Prototype]]` is `vm->function_proto` and whose properties object matches a current `vm->instanceof_cache` entry (`rhs_props_shape`, `proto_epoch`, and inline `proto_slot` bounds), which certifies default `Function.prototype[Symbol.hasInstance]` without caching the slot value. Primitive `lhs` values return `false` before reading the `.prototype` slot, preserving ES2024 `OrdinaryHasInstance` evaluation order. For `CELL_OBJECT` and the eight built-in object cell kinds storing their prototype at offset 8 (`CELL_ARRAY`, `CELL_CLOSURE`, `CELL_NATIVE_FN`, `CELL_PROMISE`, `CELL_MAP`, `CELL_SET`, `CELL_WEAKMAP`, `CELL_REGEXP`, compile-time `_Static_assert`-locked), an unroll-disabled bounded loop walks up to 8 `CELL_OBJECT` prototype hops inline (handling direct hits, multi-level inheritance, and ordinary negative checks without calling `ibex_rt_instanceof_fast`). Chains deeper than 8 hops, proxies at any hop, unsupported cell kinds, native/bound constructors, derived classes, and cache misses fall through to `ibex_rt_instanceof_fast` and `ibex_slow_instanceof`. Out-of-line (`use_ool_helpers`) functions keep individual tests out of line.

**Deep and same-shaped classes (2026-12-23).** `record_instanceof_cache` follows up to 16 constructors on the way to `Function.prototype`, since Node's stream classes go past four. Constructors with equal property shapes share a row. A new record therefore moves a current entry with another key to the neighbouring row, and `ibex_rt_instanceof_fast` probes that row second. Each entry is checked in full wherever it is found. The inline probes read only the first row.

For a pair of positive entry branches on the same global, `recursive_entry.rs` can emit one inline probe even in a large module when it also specializes a bounded, forward-only record prefix. Both ordinary operands must share their current immediate prototype. Reload the constructor through a data cache and check the current prototype chain on every entry. Only read shape-checked own inline fields. Compare raw object identities or test for null. A miss resumes ordinary code before any observable effect.

At a recursive call, require the live global to equal the running closure. Skip the call only when the child prefix proves false and the caller immediately returns false on that result. Charge one call and preserve ordinary dispatch for finite fuel, refill, stack pressure and GC stress. All other calls and effects run in the original body.

## Implementation Status (2026-12-02)

Implemented in `crates/ibex-aot`, `crates/ibex-aot-rt`, `crates/ibex-vm/src/aot_rt.rs`, and `ibex3c --aot` / `--emit-c` / `--ubsan`:

- **Coverage:** Full GNU C11 transpilation for all `.ibc` opcodes (including `NewClosure1`, `Call0..Call3`, `CallProp0`), fuel-chunked vectorizable `Uint8Array` and unboxed numeric loops, flat 4-entry `Pic4` and bump-pointer fast paths, `entry_fp` mixed-mode interpreter interop, single-frame `ibex_slow_find_handler_in_frame`, `aot_depth >= 256` stack guard, and exact OSR-to-interpreter `DISPATCH_BUDGET` pause/resume. In the generic 2-way inline `GetById` probe (`emit_pic_get_probe`), `PIC_PROTO_INLINE` and `PIC_PROTO_OVERFLOW` read plain inherited data slots from the cached prototype holder behind the 24-bit `vm->proto_epoch` guard (reloading the holder's overflow pointer and checking slot bounds on `PIC_PROTO_OVERFLOW`), leaving accessors, proxies, dict receivers, and stale epochs on the out-of-line/slow path.
- **Unit-stride multi-cursor affine loops (`loop_opt_cursors.rs`):** Extends single-block numeric loop specialization to register-bounded ascending (`IncAndJLessN`/`JLessN`/`JLeN`, top-tested `JLess`/`Le`) and countdown (`while (--n >= 0)`) loops with one or more independent unit-stride cursors (`entry[base] + offset + iter`) over dense `Array` (`PackedDouble`, `PackedValues`, `HoleyValues`) and `Float64Array` storage, leaving `TopTest::Length` and captured-cell `TopTest::Cell` loops (`LLP 0031.001`) to `TypedNumericLoop`. The body analysis and dense chunk emitter are independent of header recognition. The analysis tracks register copies and integer constant offsets, groups bounds checks per `(array, cursor)` pair before entering the chunk, validates `TypedArray` backing-buffer handles (`ab_h == ta_h`), canonicalizes NaN stores via `f64_to_u64`, elides `RequireObject`/`ToPropertyKey` only for guarded arrays and numeric keys, preserves sequential order for aliased arrays, skips loops whose stores all forward unmodified loads, and suppresses retries after a failed guard or incomplete chunk until the next traversal (empty ranges and fuel exhaustion are neutral). The reset follows the exit label for bottom-tested and countdown loops so typed tails also rearm speculation. The chunk permits `SmallValue` bailouts only when every load and store check precedes the iteration's first observable write. Completed unit-stride cursors are reconstructed from their initial integral values and iteration count, reserving the final fuel unit for the original loop header.
- **Bounded integer arithmetic in affine loops:** For a single final store, guard nonnegative integer inputs and loads (rejecting negative zero). Accept double storage and existing small integer slots. Require a present destination and an encodable result before writing a SmallValue. Prove each intermediate fits signed 32 bits before emitting unsigned C arithmetic. A carried value must satisfy its entry bound again after every iteration. Leave cursor arithmetic to the affine plan. After each store, synchronize carried values so the original affine loop can continue at the first uncommitted iteration on any guard miss.
- **Split products in bounded loops:** With one carried value and a final low-bit mask, form the stored value plus the carry times the mask's radix. Model each mask as subtraction of a scaled right shift. Merge equal shifts only for equal operands. Emit unsigned 64-bit arithmetic only if all shifts cancel and fewer quadratic terms remain than original multiplies. The signed 32-bit proof above makes each shift operand exact, and the joined result fits below 2^62. Limit analysis to 64 instructions and degree two with at most 16 terms per result. Keep the ordinary word path on a miss.
- **Verification:** `IBEX3_AOT=1` **39/39** differential conformance vs Node, `IBEX3_AOT=1 IBEX3_AOT_UBSAN=1` **39/39** pass with zero C UB, 6/6 integration tests (`aot_integration.rs`) including `--step-fuel 300` OSR parity across mixed AOT/interpreted stacks and `IBEX_GC_STRESS=1`.
- **Performance (local x86-64):** `j7-u8-16m` **11.25 ms** (**8.66×** faster than `ibex3` interpreter, **1.77×** faster than Node V8), `m-loop` **0.80 ms** (**5.51×**), `m-call0` **3.21 ms** (**3.58×**), `m-call3` **4.36 ms** (**2.97×**), `j5-gen` **0.66 ms** (**2.36×**), `j1-4shape` **1.30 ms** (**1.39×**); standalone stripped binaries **925–1,077 KiB**.
- **First-use field unpack in `fast_leaf` (2026-12-14):** `emit_fl_pic_load` specializes `SmallValue` unpacking from the first straight-line consumer in the same basic block (`first_field_use`, stopping at labels, unrelated branches, returns, and overwrites). For specialized numeric and object-receiver consumers, `emit_fl_pic_load` keeps a straight-line monomorphic `entries[0]` own-inline fast path and shares secondary PIC lookup (entries 1–3, overflow, prototype) via inline `aot_fl_pic_probe_sv` / `aot_read_own_sv` in `dispatch_aot_inline.h` (returning raw `SmallValue` or `SV_EMPTY` on miss, which the tag guards reject directly into `FL_BAIL()`). Safety invariant: specialized unpacking produces the exact same `Value` as `unpack_sv` or calls `FL_BAIL()`, the consumer lists only include ops whose fast-leaf emitters unconditionally bail on non-object receivers or non-numeric operands (`>= FIRST_TAG_BITS`), and `aot_fl_pic_probe_sv` is only called behind those tag guards (never passed directly to `unpack_sv`). Object-receiver consumers (`GetById`, `GetByVal`, `GetByIdx`, `PutById` receiver) guard `STAG_OBJECT`; speculatively numeric consumers unpack `STAG_SMI` and `STAG_BOXED_DOUBLE` (`OFF_BD_VALUE`) inline via `f64_to_u64`. Generic consumers use 4 direct inline `PIC_OWN_INLINE` arms with `unpack_sv` plus an inline fallback loop rather than sharing `aot_fl_pic_probe_sv` or outlining secondary probes to a `noinline` helper: outlining `entries[1..3]` regressed 4-shape polymorphic generic leaves by ~+9%, and even a cold `noinline` call or unrolled generic probe introduced extra callee-saved `x27`/`x28` spills costing +6–9% on monomorphic generic leaves. Getters, absent properties (on specialized loads), unsupported PIC kinds, shape misses, and stale `proto_epoch` bail with zero observable side effects.

### Property loops

For call-free traversals with repeated named accesses and writes, select one
shape at entry and resolve each inline slot once. Only a store cache proves
writability. Check the receiver, shape, flags and capacity at every access.
Keep values in the ordinary register locals and reload fields after writes
because receivers may alias. Use the ordinary store barrier.

A failed guard resumes ordinary AOT at the failing instruction. Earlier
writes remain committed. Clear cached receiver headers before entering the
copy, since a miss may skip their producers. Debit each completed backedge
and leave the final fuel unit to ordinary code for pause and refill.

### Spread calls to JavaScript closures

For a spread call lowered to the three-argument Reflect.apply builtin, resume the interpreter at the call when its target is a JavaScript closure. This records the caller’s continuation and uses the interpreter’s fuel charge for the forwarded target. A dynamic call to the native `apply` method or `Reflect.apply` uses the original call site to forward a local guest closure. A packed argument list can enter the same frame as an interpreted call, retaining its destination, post-call PC and resumable entry charge.

For a native `String.fromCharCode` target, compiled `Reflect.apply` can use the VM’s dense Latin-1 argument handler. Check the actual unbound builtin, the ordinary array prototype and argument budget. The VM validates dense storage and character values before allocating the string. Charge the argument count only after success. Leave getters, sparse arrays, coercions, collection and fuel boundaries to the ordinary call. Keep the bound-target predicate compatible with its instrumented guest profile. Clang assigned different profile hashes to implicit and explicit nonzero tests in this handler.

For finite grants, an expanded dynamic call to a bound function also uses the compact call helper. It publishes the bound target’s frame before charging entry fuel, so a pause resumes with the original receiver, bound arguments and return site.

### Rest forwarding

On ARM64 without the JIT, an ordinary C11 function entry may use the [interpreter’s rest forwarding proof](0032.002-mixed-tier-call-contract-and-inline-pics.rfc.md). Classify preverified bodies at binding. Leave host-supplied child entries in place. Drop child proofs when restoring compiled entries from a realm template, since the saved pointers can predate a rebind. A two-parameter wrapper can select a method via `call` and forward its rest array via `apply`. Require the current selector and relative index reader to have the proved bodies in this module. Recheck each builtin, property cache and capture. The selector may return its capture directly or read its current element zero. The latter requires a present own value in ordinary array storage. Read a present element of the current ordinary array, even when a previous read used the same index.

Keep the original rest allocation. Both children must fit in the spare frame and register space. With more than two ticks, charge both entries and return the element. A miss leaves registers, nursery and fuel unchanged for the ordinary compiled body. Resuming mid-function skips this entry check.

### Ordinary constructor calls

On a finite grant the [compact constructor helper](../crates/ibex-vm/src/dispatch_compact.inc.c)
can receive a prepared frame from the allocation path. Require a real
`Construct` with the same continuation, destination and argument count.
Use the normal entry charge, depth checks and constructor return rules.
The helper must read every argument from the rooted copy if an allocation
could move it. Keep other entry points synchronous on misses, including
synthetic continuations. See [LLP 0001 §8](0001-ibex3-vm-architecture.rfc.md#8).

### Super constructor calls

For direct, spread or forwarded `super()` with an object receiver, C11 code spills live registers and finishes the current constructor in the interpreter, starting at the call instruction. The current frame is the return and exception boundary for this dispatch. The interpreter charges entry to the base constructor and owns any fuel pause there. Forwarded arguments remain in the incoming frame slots. Code before the call executes once. Superclass and prototype lookups use the existing builtin paths.

### Cached setter calls

When a C11 named property store misses its fast paths, publish the live input registers, instruction pointer and remaining fuel. Preserve both store operands even when they die at this instruction. A matching setter cache entry transfers control to the interpreter at that store. On a miss, property lookup may also identify a cacheable JavaScript setter before invoking it. Transfer at the same store in that case, even if all cache entries are occupied. The interpreter checks the live accessor and owns the entry charge, pause, exception handling and return to the caller. Every other slow assignment completes or reports its error without replay. See [LLP 0037.000 §36](0037.000-true-bun-style-aot.rfc.md#36-charge-every-cacheable-named-setter-on-entry).

### Proxy reads

When a named, length, indexed or computed read misses on a Proxy, C11 code publishes its live inputs, instruction pointer, remaining fuel and lazy captures. The compact miss path saves the live inputs once, including when a read overwrites its receiver. A graph exit without an inline property probe uses the compact probe directly. Finish the caller in the interpreter from the property instruction, before converting the key or looking up the trap. The interpreter owns the entry charge, pauses, exceptions and the post-trap descriptor check. It runs this trap invocation even if the callee also has a compiled entry. See [LLP 0001 §8](0001-ibex3-vm-architecture.rfc.md).

### Array callback returns

A [compact C11 call](../crates/ibex-vm/src/dispatch_compact.inc.c) can enter
an interpreter frame for a verified, finite-fuel `forEach` callback.
Preserve the destination and exact call continuation. Enter at the
first instruction with the existing budget. A callback return reads
the next element or returns `undefined` to the compiled caller.
On a pause, preserve the innermost guest frame for interpreter
resumption. See [LLP 0031.002](0031.002-larger-array-callbacks.rfc.md#resumption)
for the traversal charge.

## Android standalone arguments

The generated C main and SSA object entry can reach the static AOT runtime without Rust initializing its process arguments on Android. The standalone entry uses the Rust host arguments when available. Otherwise it reads the kernel’s NUL-delimited process argument vector from `/proc/self/cmdline` before starting the VM. It skips the program name, preserves empty arguments and whitespace, and rejects unreadable or malformed arguments. The full and trimmed packages share the existing CLI parser and fuel checks.

### Filtered property copies

AOT can bypass the temporary key array for a filtered for-in loop that
checks a captured hasOwnProperty with .call and copies the surviving values
into a private empty literal. The destination must be fresh on every incoming
path. The loop temporaries must be dead at the exit. The ordinary bytecode
path remains available for resumption and every failed guard. The method can
also be an element of a captured array of variables, with the same checks.

The VM caches up to four source slots in destination order and a final shape
per module, site, source shape, prototype shape and epoch. Plans use existing
default transitions only. The enumeration cache supplies the original count,
including excluded names. Reset and module collection discard the plans.
No plan contains heap pointers.

Before publication, check the live methods, enumeration and prototype chain,
exclude inherited setters, accessors and special names, and gather all values
without allocation. Boxed doubles and non-nursery destinations take the
ordinary path. A hit installs the slots and shape without a safepoint and
charges one backedge per remaining key. A tight budget or GC stress retains
the original loop.
