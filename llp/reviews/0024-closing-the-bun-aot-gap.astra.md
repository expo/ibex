# Panel Review — LLP 0024 (Pass 1, Blind)

- **Seat:** Seat 3 (wt 3) — Astra (`codex exec -s read-only -m gpt-6-astra -c model_reasoning_effort="max"`)
- **Date:** 2026-12-08
- **Target:** `llp/0024-closing-the-bun-aot-gap.research.md`
- **Verbatim output:**

---

I found four fundamental concerns. This is a read-only source review; I did not rerun the timings.

1. **Aligned `StructView` storage does not justify typed `float*`/`double*` access.**

   `StructView` overlays caller-owned byte buffers. Alignment establishes where an access can occur, but does not establish C’s effective-type requirements. An aligned byte array is still not necessarily valid storage for dereferencing a `float*`. This breaks the proposed “low risk, preserves bit-exactness” foundation of 0024.000. The implemented [StructView design](/Users/ccheever/projects/ibex3/llp/0020.015-ibex-ts-ecosystem-superpowers.rfc.md:33) deliberately uses constant-size `memcpy`.

   **Instead:** retain `memcpy` loads/stores, introduce byte-pointer induction, and communicate proven alignment and byte-offset ranges to Clang. Preserve the FP boundary. Direct typed accesses would require a stronger storage contract than the existing ABI provides.

2. **The real-app bottleneck attribution does not follow from the evidence used.**

   The repository’s [folded profiler counts deterministic fuel](/Users/ccheever/projects/ibex3/crates/ibex-inspect/src/profiler.rs:1), not CPU samples. Consequently, `25,782` runtime weights do not establish that Promise machinery consumes almost all execution time. Low `slow_*` counts likewise cannot establish that 98% of time is in fast paths.

   There is also no blanket `has_exception_handlers` veto in the counted-loop detector: [the report adds that label whenever handlers exist](/Users/ccheever/projects/ibex3/crates/ibex-aot/src/report.rs:85), while [loop detection still runs](/Users/ccheever/projects/ibex3/crates/ibex-aot/src/analyze.rs:522). Two adjacent report labels do not establish causality. Finally, the claimed async regression compares **10 ms interpreter execution** with **16.2 ms AOT wall time**; the supplied wall measurements are 16.3 versus 16.2 ms.

   These mistakes undermine the proposed mechanism and prioritization of 0024.003.

   **Instead:** collect time-weighted profiles, identify the actual selected native functions, and inspect the exact failed loop pattern. Scope the RFC around one demonstrated source of elapsed time.

3. **The wide-arity payoff assumes expensive calls survive compilation and become eligible after widening.**

   The frontend already [inlines eligible expression and statement bodies](/Users/ccheever/projects/ibex3/crates/ibex-compile/src/facts.rs:250) without a three-argument restriction. A function remaining in a report does not prove its hot call sites remain. Surviving calls also face independent fast-leaf restrictions: [112 bytecode bytes, 48 instructions, 24 registers, and restricted effects/control flow](/Users/ccheever/projects/ibex3/crates/ibex-aot/src/fast_leaf.rs:149). Moreover, the report’s `aot_compiled` field is actually [eligibility](/Users/ccheever/projects/ibex3/crates/ibex-aot/src/report.rs:56), not the final selection under 128 KiB.

   Therefore, the claimed `40 → 20–24 ms` improvement is not established by parameter counts.

   **Instead:** inspect surviving hot call sites, final selection, and every remaining eligibility blocker. Measure arity widening separately from register promotion and helper inlining before committing to the combined payoff.

4. **The JSON scanner lacks the facts needed for the promised near-zero bounds checks.**

   Its [loop condition](/Users/ccheever/projects/ibex3/bench/v02-kernels/json-token-scan.ibx.ts:20) bounds `count` against `outKind.length`, but writes also target independently sized `outStart` and `outLen`. Monotonicity cannot prove those other arrays are sufficiently long. This is a missing precondition for the proposed optimization, not merely an inference weakness.

   **Instead:** use guarded loop specialization with sufficient output-capacity checks and the original checked fallback, or introduce explicit source contracts and measure that changed kernel separately. Prove non-wrapping induction as part of the specialization.

For the five directional questions, confidence below refers to the recommendation, not the projected speedup:

1. **Portfolio — narrow and reorder. Confidence: 92/100.**  
   Take the Farkas compile-latency fix as an independent first deliverable. Perform the real-app attribution work immediately, then prioritize the demonstrated portions of 0024.001 and the general allocation/concat improvements in 0024.002. Keep 0024.003 as research until one mechanism is established; exception handling and async machinery do not form a natural single implementation track. Separate 0024.000’s compile-time and runtime acceptance criteria.

2. **Register/helper ceilings — decouple them first. Confidence: 93/100.**  
   Separate frame storage from helper-inlining policy. Allow selected hot operations or loops to use inline helpers while retaining frame-backed storage and cold outlined paths. Only add selective scalar promotion if that experiment shows remaining register-memory overhead. Avoid a global threshold increase as the starting design. Use the existing final-object size measurement to enforce 128 KiB. The current source threshold is [48 registers](/Users/ccheever/projects/ibex3/crates/ibex-aot/src/emit.rs:38).

3. **Concat `.length` — general paths first; a small peephole is reasonable afterward. Confidence: 90/100.**  
   Prioritize short Latin-1 concat and fresh-literal initialization because they serve escaping values and real applications. A guarded, single-use concat-length optimization is legitimate, but should remain a small local rule with preserved fallback and fuel behavior. Its microbenchmark gain should not establish the general concat track’s success.

4. **Unchanged `k3` — pursue pointer/range improvements; defer FMA. Confidence: 96/100.**  
   Keep `bit-exact`, its FP fence, and byte-safe accesses. The supplied ablations do not isolate the unchanged-source benefit: the best result combines addressing changes with branch hints. There is no defensible compiler-only prediction of approximately 7.2 ms yet. Measure range propagation, pointer induction, and their combination separately on the unchanged kernel. Opt-in FMA distracts from this parity objective.

5. **Missed lever — evaluate existing offline PGO before proposing another architecture. Confidence: 85/100.**  
   Compare `auto` selection with CPU-profile-guided selection plus existing shape/callee feedback under the same 128 KiB cap. This can distinguish inadequate native coverage from poor generated code and runtime costs. The infrastructure already exists in [LLP 0023](/Users/ccheever/projects/ibex3/llp/0023-dfa-regexp-instanceof-pgo-feedback-and-build-pgo.research.md:58). I see no evidence yet for a single architectural change that halves the 10-app total; this comparison is the most useful missing experiment before expanding 0024.003.
