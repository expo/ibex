# LLP 0037: Static Whole-Program AOT (Bun-AOT-style compilation without a profile)

**Type:** RFC
**Status:** Draft
**Systems:** AOT, JIT (`crates/ibex-ssa`), Compiler, Bytecode, VM, Standalone, Benchmarks
**Author:** Charlie Cheever / Claude
**Implementer:** Charlie Cheever / Claude (branch `rfc/static-whole-program-aot`)
**Date:** 2026-12-19
**Revised:** 2026-12-19. Two blind panel passes (Astra, Fable, Neon; `llp/reviews/0037-rfc.p{1,2}.*`),
then an owner decision the same day to make the `rules/NOT-DOING.md` scope trade now. SSA is
the target backend. Every stage is dated and gated, and the C11 JS transpiler is deleted when
SSA becomes the default.
**Related:** LLP 0004, LLP 0005.006, LLP 0019, LLP 0019.003, LLP 0024, LLP 0029, LLP 0032, LLP 0032.009, LLP 0032.010, LLP 0037.000

---

## 1. Summary

**Current priority, 24 December 2026.** [LLP 0037.000](0037.000-true-bun-style-aot.rfc.md#current-priority)
sets the application goals. Finish the [bounded Ibex3 comparison](0037.000.000-ibex4-execution-architecture.rfc.md#7-choose-an-architecture-before-integrating-it)
and keep the [Laser S planner](0037.000.001-native-regions-across-calls.rfc.md#10-run-the-first-laser-s-planner-offline)
offline. The [first scope](0037.000.001-native-regions-across-calls.rfc.md#11-the-first-scope-misses-the-coverage-threshold)
covers too little elapsed time to justify lowering it. The
[representation-first proposal](0037.000.002-representation-first-engine.rfc.md#1-decision-requested)
starts with ordinary objects. Measure the value of keeping field
facts across calls and branches on all ten programs. Defer a
different heap layout and collector until the ordinary version
leaves enough measurable work to justify them.
Keep optimized C11 as the control and native Bun as the external target.
The four stages below still govern backend migration.

Bun now has a true ahead-of-time compiler (`bun compile`, experimental). It compiles the whole
program and its reachable npm code to machine code at build time. Static analysis
drives specialization without a training run. The executable runs without a JIT.

The migration baseline takes verified bytecode through `ibex-ssa` to a native
object linked with the AOT runtime. Ibex4 may replace the optimizing passes
and their internal representation while retaining those input and output
contracts. Retire the JS C11 transpiler only at the [default switch](#93-default-switch-and-deletion)
after the full Gate C passes.

Ibex already has:
- one verified `.ibc` per bundle
- built-ins frozen by default
- a C11 typed tier whose failure and invalidation model is proven in production
- an SSA compiler shared with the opt-in JIT, with `.o` writers

What is unproven:
- whether SSA AOT can match C11 on real apps
- whether static analysis of type-erased bytecode can stand in for live feedback

Four stages, each with a date and a gate:

| Stage | By | Delivers | Gate |
|---|---|---|---|
| **A** measure (§6) | 2026-12-23 | Attribution of jitless time and the gap facts could close | Stop the facts work (Stage B) if the gap is small |
| **S** SSA AOT bring-up (§7) | 2027-01-15 | `--aot=ssa` correct on both architectures, calls, generic lowering, the typed-tier failure model | Zero-fact SSA matches C11 AOT |
| **B** facts (§8) | 2027-01-29 | Profile-fed and Link-fed SSA AOT, measured in time | Link proceeds only if it retains most of the profile-fed gain |
| **C** default switch (§9) | 2027-02-26 | `ibex-link` at full scope, packaging, SSA default, deletion of the C11 JS transpiler | SSA plus facts ≥ C11 on real apps, compile ≤ 2 s, Hermes parity |

## 2. Bun's design

[Bun 1.5.0](https://bun.com/blog/bun-v1.5) shipped this compiler on December 18.
The [engine design](https://bun.com/bun-aot-how) describes its specialization strategy.
The release also supports optional profile-guided code ordering on Linux. Measure
the executable directly on our workloads.

| Aspect | Bun AOT |
|---|---|
| Pipeline | Source and TS go to its own SSA. Then Scan (per-function summaries), Link (interprocedural fixpoint), Plan, Walk, Emit |
| Type source | Static only. Checked TS types and inferred JS types choose speculation and never remove a check. |
| Unknown sites | Shared stubs with per-site caches. Code is never patched. |
| Guard failure | No exit. A generic diamond arm, a generic loop version, or a slow function version |
| Built-ins | Most existing methods are read-only, with [exceptions](https://bun.com/docs/compiler/compatibility#built-in-objects-are-read-only). |
| Costs | No build cache, cold code is compiled too, no breakpoints, no cross-compilation |

Bun seeds speculation from checked TS types. Ibex's `.ibc` erases them (`ibex-compile/src/ts.rs:24-36`),
so Bun's result would not transfer even if verified.

## 3. Where Ibex is today

All file references are to `main` at `f70d0655`.

| Need | State | Evidence |
|---|---|---|
| Binding bar | Default C11 AOT beats pinned Hermes on 21/21 canonical workloads | LLP 0024 §2.2 |
| Jitless real-app speed | C11 AOT can lose to the interpreter (`css-linter-postcss` 56 ms against 49 ms). The [ten-app pilot](0037.000-true-bun-style-aot.rfc.md#2-the-execution-gap) uses selective C11. | LLP 0029 §7.3 |
| JIT real-app speed | 10 apps: `ibex3 --jit` 564 ms vs Bun 1.4.5 JIT 299 ms, JIT against JIT. No breakdown, and no warm number with compile time removed. | LLP 0032 §2 |
| C11 build cost | 15–25 s on large apps, and needs a C compiler | LLP 0029 §7.2 |
| Typed-tier facts | `closed_world.rs`: a class-bitmask fixpoint, calls resolved by name. Only classic-script `C.prototype.m =` code with ≤ 30 classes. | `closed_world.rs:76-537`, `typed_emit.rs:1096-1218` |
| Typed-tier entry and invalidation | Witnesses for globals, classes and methods. Re-checked at entry after testing that no prototype changed and no major collection ran. Per-VM state. | LLP 0024 §11.1 |
| Typed-tier layouts | Prototypes, frozen objects, dictionary-mode objects and unknown own properties never match. Setters and read-only properties on the chain are excluded. Shape families and inline capacity are handled. `ty_learn` verifies field order and prototype. | LLP 0024 §11.2, `typed_runtime.c:625-655` |
| Typed-tier failure | Exits write interpreter-format frames, innermost first. "Completed stores and fuel charges are final." Backoff for 16 refills or 1,024 calls. Calls compare closure, module, function and argument count. | LLP 0024 §11.1, §11.5, §11.6 |
| SSA `.o` backend | Writers for ELF x86-64, ELF arm64 and Mach-O arm64. The [macOS arm64 pilot](0037.000-true-bun-style-aot.rfc.md#2-the-execution-gap) linked and ran ten apps with a platform warning. ELF arm64 and iOS still need separate tests. Compiles 108–150× faster than Clang on x86-64. | `driver_obj.rs:20-24`, `ssa_e2e.rs:169-268`, LLP 0029 §7.2 |
| SSA in AOT mode | `from_pgo` fills 2 of 23 snapshot fields. Speculation is gated on `live_realm`. Interpreter speed with no live feedback (`mixHash` 57 ms vs 56 ms), against 6 ms for `--jit` on the same compiler. | `snapshot.rs:71-200`, `build_inline.rs:67-68`, LLP 0029 §7.3 |
| SSA AOT gaps | Silent refusals. `PutGlobalById` and some opcodes always deopt. Direct calls are jit-only, so calls go through `CallSlow`. Single-frame deopt. No backoff outside `feature = "jit"`. Selection and text budget ignored. | `main.rs:590,617`, `build.rs:932-940,1462-1469`, `x86_64_call.rs:201`, `hir.rs:206-210`, `jit_rt.rs:465-520` |
| Live snapshots | `FeedbackSnapshot::capture_live` already records what the JIT speculates on | `snapshot.rs:204` |
| Why the JIT barely helps real apps | Over seven apps in steady state the JIT is 1.3× faster than the interpreter and 3.9× behind Bun. 77% of samples stay in the interpreter loop and 4% in JIT code. Even when every hot function is forced to compile, compiled code rarely runs: unsupported operations exit on every call, and hot callees are retired. LLP 0032.010 plans the fix. | [LLP 0032.009 §60](0032.009-jit-measurements-from-stage53.research.md#60-why-the-jit-barely-speeds-up-real-applications-on-an-m1-max-2026-12-19) |
| Frozen built-ins | Lockdown on by default | `vm_config.rs:113`, `lockdown.rs:430-501` |
| Trust | `ibex-aot`, `ibex-ssa` and emitted code are outside the verified boundary | `TCB.md` §1 |

## 4. Problem and scope

The Hermes bar is met. This program targets three unblocks:
1. **Real-app execution speed where no JIT is allowed** (packaged CLIs, iOS).
2. **Clang-free AOT builds:** sub-second compiles and no C compiler for standalone `--aot`.
3. **One compiler** for the JIT and AOT, instead of two native code generators for JS.

Boot is a guard rail at every gate. Module init stays bytecode, and canonical boot and
execution keep parity with pinned Hermes.

**Scope trade (2026-12-19).** `rules/NOT-DOING.md` now allows replacing the C11 JS AOT backend
with the SSA object emitter. By owner decision, no doing-list item was retired. `.ibx.ts` C11
leaves stay. The C11 JS transpiler, including the typed tier and `closed_world.rs`, is deleted
in the same change that makes SSA the default (Stage C). That follows "Delete; don't
deprecate." C11 may keep improving until then. Stage C measures parity against C11 as it
stands at that point. Freeze the optimized C11 control for each experiment.
Archive the source, flags, profiles, runtime and binaries so comparisons
remain repeatable after the switch.

## 5. Decisions

These decisions govern the migration baseline. The [Ibex4 experiment](0037.000.000-ibex4-execution-architecture.rfc.md#4-make-recovery-the-first-deliverable)
can change how optimized code represents internal calls and reconstructs
logical frames. Preserve the public VM interface, live guards on predictions,
exact effects, fuel and suspension. A new proof rule or a change to production
exit policy needs an explicit decision before adoption.

1. **Predictions only.** No fact from Link or a profile removes a check. Facts choose which
   guard to emit and which fast path follows it. Checks are removed only by intra-function
   proofs `ibex-ssa` already makes. Letting Link remove checks needs its own RFC, TCB
   treatment, and a build where every removed check becomes a trapping assertion.
2. **Port the typed tier's failure model to SSA.**
   - **Exits:** a failed guard exits to the interpreter at the exact PC. SSA already does this
     for one frame. Inlined frames are written innermost first, with stores and fuel final
     (LLP 0024 §11.6).
   - **Backoff:** after an exit, the function runs its **zero-fact copy** for a deterministic
     window (16 fuel refills or 1,024 calls, as in the typed tier), then retries.
   - **Zero-fact copy:** an SSA compile of the same function with no facts. Its sites use
     per-site caches. Stage S's gate makes this copy as fast as C11, so a misprediction costs
     the zero-fact speed, not interpreter speed.
   - **No diamonds and no loop restarts:** guards dominate what follows and can be hoisted.
3. **Descriptors carry facts across VMs. Binding stays inside one VM.**
   - **Descriptor contents.** Profiles and Link emit *layout descriptors*: ordered atoms, the
     expected prototype (a descriptor or a frozen intrinsic), and plain-writable-data
     requirements. They never carry shape ids.
   - **Binding.** A runtime shape is bound to a descriptor only through the typed tier's
     learning rules (§3). A mismatch leaves the descriptor unbound, and unbound means exit.
   - **What keeps a binding valid:**
     - Entry witnesses for globals, methods and prototypes, together with
       `proto_mutation_epoch` and the no-major-GC check.
     - A `shape_generation` change clears all bindings.
     - Calls compare the closure itself, which covers its environment.
     - Hoisted guards are not carried across calls that can run user code.

   Binding tables are VM-owned. The binder is AOT runtime code, outside the verified boundary
   like the rest of AOT, and `TCB.md`'s AOT entry names it when it lands.
4. **Fuel invariant.** Every path charges exactly what the interpreter charges for the same
   bytecode at the same points. Checked with bit-identical `--step-fuel` at arbitrary budgets.
5. **Lockdown is a precondition** for facts about built-ins. With `--no-lockdown`, intrinsics
   are unknown.
6. **Analyse `.ibc`.** Every host already produces one verified bundle.

## 6. Stage A — measure (by 2026-12-23)

- **Configurations** in `bench/run.mjs` and `bench/real-apps.mjs`:
  - interpreter
  - C11 `ibex3-aot`, default and `--aot-select auto`
  - `--aot=ssa`
  - `--jit`, with warm execution reported with compile time removed
  - Bun 1.5.0 native (`bun compile`) and Bun JIT as separate entries
  - pinned Hermes: the canonical 21 workloads, and the real apps where it runs

  The historical `bun-aot` label in `bench/run.mjs` runs `bun build --compile`
  without `--aot`. Keep those measurements separate.
- **Hosts:** Linux x86-64 and macOS arm64, interleaved, N ≥ 5. Record boot, warm execution,
  RSS, binary size and compile time.
- **Jitless and long-running workloads:** the jitless arm64 mobile suite
  (`bench/jitless-arm-mobile.md`) and one long-running app loop (≥ 5 s).
- **Attribution** of the best jitless configuration per app: module init, interpreted bytecode,
  compiled code by operation class (property access, calls, arithmetic, element access),
  built-ins, GC.
- **Explain every app where C11 AOT loses to the interpreter.** Stage S must not inherit the
  same loss.

Definitions:
- **J** is the best jitless 10-app total, the best configuration per app.
- **W** is the warm `--jit` total with compile time removed. It is what this compiler reaches
  with live feedback.
- The gap is **G = J − W**. **A** is the fact-addressable share of J.

**Preliminary result** (2026-12-19, [LLP 0032.009 §60](0032.009-jit-measurements-from-stage53.research.md#60-why-the-jit-barely-speeds-up-real-applications-on-an-m1-max-2026-12-19)).
On an M1 Max across seven apps, W was 263.5 ms against an interpreter J of 343.5 ms, so G is
about 23% of J. C11 AOT was not measured. G is small for a different reason than this stage
assumed. On real apps, compiled code rarely runs. Unsupported operations exit on every call, and
hot callees are retired after exits that recompiling cannot remove (§60.7). Facts in Stage B are
worth only what compiled code does with them. Stage B therefore waits on Stage 1 of
[LLP 0032.010](0032.010-making-compiled-code-run-on-real-applications.rfc.md), a spike that
measures whether generic compiled code beats the interpreter once it runs.

**Stop** Stage B if G < 15% of J, or A < 30%. Stage S and the backend replacement still go
ahead for the Clang-free and one-compiler unblocks, but without the facts work.

## 7. Stage S — SSA AOT bring-up (by 2027-01-15)

- **arm64 end to end.** Link and run Mach-O and ELF arm64 objects in tests. Choose between a
  stub table and `jit_helpers`. Pin `aarch64_jscvt` to the target CPU (`lib.rs:69`).
- **Async suites under `--aot=ssa`:** `conformance`, `test262-core`, `real-libs`,
  `IBEX_GC_STRESS=1`, and bit-identical `--step-fuel`. No new blocking check.
- **Report refused functions** (`BuildError`, `declined_ops`), and track the refusal rate per app.
- **Generic lowering** of `PutGlobalById`, `Throw`, `Delete*`, `NewObjectWithProto`,
  `NewRestArray` and `UShr` instead of deopt.
- **Calls without the JIT feature:** direct stubs, prepared-frame entry (LLP 0032.002), and
  register-argument entries matching the C11 convention introduced in ABI 10. Argument kinds are checked at callee entry.
- **Per-site caches** for unpredicted property sites in AOT code. Generic `HirOp::GetById`
  already keeps its IC index (`build.rs:882-918`).
- **Failure model** (Decision 2): backoff outside `feature = "jit"`, zero-fact copies, and
  multi-frame `DeoptState` for inlined callees.
- **Honour `--aot-select` and `--aot-text-budget-kb`** on the SSA path (`main.rs:590`).
- **Split files at the cap first:** `build.rs` (1499), `build_inline_helpers.rs` (1499),
  `aarch64.rs` (1497), `aarch64/packed.rs` (1498), `slots.rs` (1484), `build_inline_cfg.rs`
  (1482) and `snapshot.rs` (1479).

**2026-12-19 implementation.** [LLP 0037.000 §8](0037.000-true-bun-style-aot.rfc.md#8-first-implementation-on-arm64)
records the arm64 results for guarded reads and calls, unsigned shifts, selection, native
entry counts and JIT-less app-linked units. [§9](0037.000-true-bun-style-aot.rfc.md#9-entering-native-loops-from-bytecode)
adds prelinked loop entry and tests returning calls. MiniSearch now beats the
interpreter on the M1 Max. [§10](0037.000-true-bun-style-aot.rfc.md#10-spatial-from-coordinates-to-triangle-updates)
traces the first Spatial store and tests guarded numeric calls using local
capture predictions. [§11](0037.000-true-bun-style-aot.rfc.md#11-messagepack-and-short-strings)
shares the guarded string loops with the JIT-less VM and measures MessagePack
under the default selection. [§12](0037.000-true-bun-style-aot.rfc.md#12-staying-native-across-short-methods-and-loop-iterations)
keeps the §11 object files fixed and measures verified short methods,
argument forwarding and loop backedges in the linked VM.
[§13](0037.000-true-bun-style-aot.rfc.md#13-returning-a-two-number-record)
and [§14](0037.000-true-bun-style-aot.rfc.md#14-reading-a-string-code-unit-through-a-live-method)
keep a record return and a guarded string method in arm64 SSA.
[LLP 0037.000 §15](0037.000-true-bun-style-aot.rfc.md#15-appending-a-run-of-strings-through-a-method) batches calls in a string append loop that runs in bytecode.
[§16](0037.000-true-bun-style-aot.rfc.md#16-machine-work-on-a-successful-native-path)
compares a complete search with Clang, measures work per visited edge and
tests whether a callback or a fuel pause can still recover the right state.
[§17](0037.000-true-bun-style-aot.rfc.md#17-guarded-indexed-loops)
lowers indexed reads and arithmetic together in arm64 SSA while retaining
the original VM resumption points.
[§18](0037.000-true-bun-style-aot.rfc.md#18-a-profiled-call-with-a-native-miss-path)
tests optional sampled two-argument calls and a native continuation on a miss.
[§19](0037.000-true-bun-style-aot.rfc.md#19-optimize-whole-paths-against-native-references)
starts a separate recovery plan and compares whole paths with Clang
and Bun using the same application inputs.
[§20](0037.000-true-bun-style-aot.rfc.md#20-compile-a-decision-graph-before-selecting-the-body)
separates a verified decision graph from its machine lowering and keeps
selection conditional on the final plan.
[§21](0037.000-true-bun-style-aot.rfc.md#21-profile-native-blocks-before-choosing-a-path)
uses standalone block counts for two offline arm64 trials within that selection.
[§22](0037.000-true-bun-style-aot.rfc.md#22-keep-a-checked-property-value)
tests a live builtin lookup and reuse of checked reads at control-flow joins.
[§23](0037.000-true-bun-style-aot.rfc.md#23-learn-which-edge-to-follow)
tests successor counts, fall-through and conditional selects on arm64.
[§24](0037.000-true-bun-style-aot.rfc.md#24-place-machine-blocks-across-joins)
counts local machine edges inside SSA blocks and gives competing
predecessors a single fall-through into each join.
[§25](0037.000-true-bun-style-aot.rfc.md#25-keep-callback-operands-in-registers-across-iterations)
compares a guarded two-field callback with reuse of checked values
across a counted loop and measures how often each path executes.
[§26](0037.000-true-bun-style-aot.rfc.md#26-check-a-methods-writes-before-committing-the-call)
checks the complete effects of an indexed store method before charging
the call, then measures the result on three Spatial inputs.
[§27](0037.000-true-bun-style-aot.rfc.md#27-count-fast-hits-before-and-after-the-first-pause)
splits diagnostic counts at the first suspension and checks how much
optimized work remains after resumption.
[§28](0037.000-true-bun-style-aot.rfc.md#28-carry-checked-views-through-loop-entry)
extends the lifetime of checked array kinds through entry and the loop,
then measures which gains transfer from an extracted script to Spatial.
[§29](0037.000-true-bun-style-aot.rfc.md#29-reenter-a-counted-callback-after-suspension)
lets the VM recheck a signed loop plan at a callback after a pause,
then measures the work recovered at several fuel grants.
[§30](0037.000-true-bun-style-aot.rfc.md#30-use-a-checked-sentinel-as-the-first-loop-index)
uses a signed word from an earlier branch to seed the numeric loop.
[§31](0037.000-true-bun-style-aot.rfc.md#31-keep-runtime-profile-builds-comparable)
preserves Clang options during profile use and separates the dispatcher
from the other C code in a runtime comparison.
[§32](0037.000-true-bun-style-aot.rfc.md#32-keep-the-dispatcher-out-of-runtime-pgo)
keeps the ordinary dispatcher through both Clang profile passes on
arm64 macOS and checks the result against the manual comparison.
[§33](0037.000-true-bun-style-aot.rfc.md#33-train-on-resolved-interpreter-calls)
compares sampled stacks with resolved calls under a change of input.
It separates prediction coverage from what the compiler emits.
[§34](0037.000-true-bun-style-aot.rfc.md#34-use-the-checked-fields-for-the-next-call)
uses a guarded run's live operands for its last callback.
[§35](0037.000-true-bun-style-aot.rfc.md#35-count-block-visits-per-completed-call)
reports how many visits fit inside a completed native call and
compares the inner and outer Spatial loops.
[§36](0037.000-true-bun-style-aot.rfc.md#36-charge-every-cacheable-named-setter-on-entry)
makes setter entry resumable on cache fills and checks Prettier
at the exact fuel limit across stock C11 and SSA selections.
[§37](0037.000-true-bun-style-aot.rfc.md#37-count-reads-between-stores)
extends joint read and write selection to two-output transforms
and checks Float32 elements in straight-line functions.
[§38](0037.000-true-bun-style-aot.rfc.md#38-share-the-probes-across-independent-runs)
shares the validation code across independently checked runs
separated by calls.
[§39](0037.000-true-bun-style-aot.rfc.md#39-remeasure-the-ten-applications) ranks the remaining time
gap to Bun. [§40](0037.000-true-bun-style-aot.rfc.md#40-train-the-generated-code) combines observed
functions with machine profiles and tests transfer to unseen inputs.
[§41](0037.000-true-bun-style-aot.rfc.md#41-inline-a-call-that-returns-a-temporary-pair) forwards two
fields directly to the caller. [§42](0037.000-true-bun-style-aot.rfc.md#42-forward-rest-arguments-through-two-checked-calls)
skips a temporary argument array and two calls on a checked path.
[§43](0037.000-true-bun-style-aot.rfc.md#43-enter-a-cached-proxy-get-trap-once) preserves the cost of
entering a cached Proxy trap from compiled property reads.
[§44](0037.000-true-bun-style-aot.rfc.md#44-choose-an-executable-on-the-whole-application) compares
the selected executables on all ten unchanged applications.
Rebuild all objects and runtimes for ABI 13.
Keep SSA opt-in and the facts work gated until both hosts pass.

**Gate S** (both hosts):
- zero-fact `--aot=ssa` within 10% of C11 AOT on 10-app execution, and no app slower than the
  interpreter
- compiles ≥ 10× faster than C11
- all async suites green
- canonical Hermes parity

If Gate S fails after the three fix rounds `rules/RULES.md` allows, stop and bring the
attribution to the user.

## 8. Stage B — facts, measured in time (by 2027-01-29)

Every variant compiles through SSA AOT with Decisions 1–3. Each uses the same text budget and
runs on inputs held out from any training run. Coverage starts with the opportunity class
Stage A ranked first.

- **Z (zero facts):** Stage S output. This is the floor.
- **E0 (local control):** descriptors inferred inside one function only.
- **E1 (profile-fed):** one training run per app under `--jit` records
  `FeedbackSnapshot::capture_live` per hot function. Shape ids are converted into Decision 3
  descriptors, serialized, and loaded by `FeedbackSnapshot::from_descriptors`. If the gate
  passes, this ships as `--aot-feedback`. A bad profile costs speed, never correctness.
- **E2 (Link-fed, profile-free):** a prototype Scan/Link over `.ibc` emits the same descriptor
  format. It covers:
  - 0-CFA with closure-identity sets, with 1-CFA on small helpers where visitors collapse
  - structural grouping
  - number and element kinds
  - widening on computed-key writes, `delete`, `defineProperty`, `__proto__`, unknown natives,
    callback-invoking intrinsics, and reachable `eval`/`Function`

  A profile-free planner chooses sites by static position.
- **Audit first:** for each `live_realm` gate and snapshot field, does it depend on heap
  identity or only on a type fact? Only type-fact consumers are opened to descriptor input.

**Gate B** (per host, as shares of the Stage A gap G):

| Result | Decision |
|---|---|
| E1 closes ≥ 40% of G, no app slower than Z, Hermes parity holds | `--aot-feedback` ships in Stage C |
| Additionally, E2 retains ≥ 60% of E1's gain, beats E0 by ≥ 10% of G, and no app is slower than Z | `ibex-link` at full scope goes into Stage C |
| E1 < 15% of G | No facts in Stage C. Record why here. |
| Anything else | Bring the numbers to the user: E1 only, TS hints (§10), or neither |

## 9. Stage C — full Link, packaging, default switch (by 2027-02-26)

### 9.1 `crates/ibex-link` at full scope (if Gate B approved it)
- **Scan**, per function and in parallel: allocations, reads and writes by atom, calls with
  callee values, returns, cell, upvalue, global and export-slot flows, and escapes.
- **Link**: closure identity through export cells, upvalues and globals. Methods resolved
  through descriptor → prototype chain (ES `class` and `C.prototype.m = f`). Param and return
  facts propagated by SCC. Field kinds. Once-written constants, as guarded predictions.
- **Plan**: static-position frequency, run-once init kept as bytecode, text budgets, optional
  merging of `--aot-feedback` profiles.
- **Built-in summaries** for frozen intrinsics: effects, result kind, and whether a call
  allocates or invokes callbacks.
- **Escapes**: dynamic code, addons, FFI, and host-declared embedder entry points, whose
  arguments are `Any`.
- Scan summaries cached by function content hash.

### 9.2 Packaging
- `ibex build --aot=ssa` in standalone. `ibex-standalone-aot-rt` installs the root stack and
  stubs as `aot_rt.rs:461-466` does.
- Linking: an in-process linker for one `.o` plus the runtime archive, so no C compiler is
  needed. Fall back to system `ld` if the in-process linker misses Stage C's date.
- iOS: Mach-O arm64 through Xcode, with code signing verified on a device.

### 9.3 Default switch and deletion
**Gate C** (both hosts, plus the jitless arm64 mobile suite):
- SSA AOT with whatever facts Gate B approved ≥ C11 AOT on 10-app execution
- compile ≤ 2 s for the largest real app
- binary no larger than C11 AOT's
- RSS ≤ the interpreter
- canonical boot and execution parity with pinned Hermes
- all async suites green

When Gate C passes, one change:
- SSA becomes the default for `ibex3c --aot` and `ibex build --aot`
- the C11 JS transpiler is deleted, including the typed tier, `closed_world.rs` and its runtime
  (`typed_runtime.c`, `aot_typed_rt.rs`)
- `.ibx.ts` C11 leaves stay
- `TCB.md`, LLP 0004 and LLP 0024 are updated

If Gate C misses, both backends remain. Record the gap here and set a new date, or stop.

## 10. Not authorised: TypeScript hints

A `.ibc` trailing section (a new flag bit plus a verifier change) carrying declared types as
speculation seeds. It needs a dated revision, and only if E2 falls short on typed apps.

## 11. Verification

- **`IBEX_AOT_LIE=<seed>`** corrupts descriptors and predictions at build time. Every suite
  must pass bit-identically, and corrupted descriptors must stay unbound.
- **Mutate-after-bind tests:**
  - replace or delete a user prototype method
  - add an accessor on a user prototype
  - `setPrototypeOf` on a prototype
  - two closures with the same `fn_id` but different environments
  - shape-table sweep and shape-id reuse
  - more than 4 shapes per descriptor
  - an atypical first instance
  - two VMs in one process
- **Fuel:** `--step-fuel` at small prime budgets across every exit and backoff, bit-identical
  to the interpreter.
- **AOT driver** for the `ssa_e2e.rs` differential fuzz matrix, plus `check.rs`,
  `-d=clobberdead` and `IBEX_GC_STRESS=1`.

## 12. Alternatives considered

- **Bun's no-exit model** (diamonds, loop versions, extra-properties store). Diamonds break
  guard dominance unless loop versions are added too. The typed tier's exit and backoff model
  already works.
- **Feeding facts to C11 instead of SSA.** It keeps 15–25 s builds and a C compiler, and builds
  fact consumption into the backend being deleted.
- **Keeping both backends long-term.** Two native code generators for JS, and every fast path
  written twice.
- **Opt-in JIT everywhere.** Not legal on iOS, and excluded as a default.
- **Link proofs that remove guards.** Deferred (Decision 1).

## 13. Open questions

1. Do static predictions, which may be wrong more often than learned ones, need a different
   backoff window? Stage B measures exit rates.
2. Is the in-process linker worth its code over requiring `ld`? Decide in Stage C from the
   size of a minimal Mach-O and ELF static link.
3. Can boot snapshots (IBS0) prebind descriptors?

## 14. Review history

- **Pass 1** (2026-12-19; Astra 0.93 proceed with changes, Fable 0.75 proceed with changes,
  Neon 0.85 do not proceed). Agreed concerns:
  - Bun was the yardstick instead of the Hermes bar and C11.
  - The go/no-go used kernels only.
  - Learned shape ids could validate a wrong layout.
  - Proofs and predictions were mixed.
  - Fallbacks were per function and ran at interpreter speed.

  The "no implementer" flag came from packet redaction.
- **Pass 2** (2026-12-19; all proceed with changes: Astra 0.94, Fable 0.8, Neon 0.85).
  Agreed concerns:
  - Stage A had no stop.
  - Stage B gated on precision, not time.
  - Per-site diamonds contradicted guard hoisting.
  - No rule said what invalidates a binding after it is made.
  - The SSA backend track was the C11 replacement without the `NOT-DOING.md` trade.
  - Stage C was undated.

  Accepted single-seat concerns:
  - PGO as the first deliverable.
  - Held-out inputs and equal budgets.
  - A local-inference control.
  - A long-running workload.
  - Explain C11-vs-interpreter losses.

  Code inspection showed the typed tier already implements the requested failure and
  invalidation model (LLP 0024 §11), so Decision 2 adopts it.
- **Owner decision** (2026-12-19). Make the scope trade now, without retiring a doing-list item.
  That answers pass 2's Track S concern by opening the replacement instead of deferring it.
  Two reviewers had preferred cutting Track S unless the trade was made; the trade is now made.
  Neon's preference to build no fact pipeline into C11 is met, because facts go to SSA only.
  No third panel pass: two is the limit.

## 15. References

- Bun, "How Bun's ahead-of-time compiler works", https://bun.com/bun-aot-how (fetched 2026-12-19)
- LLP 0024 §2.2, §11–12; LLP 0029 §7.2–7.5; LLP 0032 §2
