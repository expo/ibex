# Panel Review — LLP 0024 (Pass 1, Blind)

- **Seat:** Seat 4 (wt 4) — Opus (`claude -p --model opus --effort xhigh`)
- **Date:** 2026-12-08
- **Target:** `llp/0024-closing-the-bun-aot-gap.research.md`
- **Verbatim output:**

---

The document's main argument doesn't hold up yet. Most of the Tier 3 gap is likely an artifact of how functions were picked for AOT, not of AOT code quality, and several of the named root causes don't match the code.

## Fundamental issues

**1. Tier 3 measured how functions were *selected* for AOT, not AOT code quality.** All of Tier 3 uses `--aot-select auto`. That is a static heuristic, not a profile:
- It keeps at most **48 functions** and **20,480 bytes of bytecode** in total (`crates/ibex-aot/src/select.rs:389-396`).
- It never picks `<script>` or the entry function (`select.rs:179`).
- In modules with more than 96 functions (prettier, graphql, react-dom, postcss bundles) it expands only 1 hop through the call graph.

So "AOT saves only 3.3% over the interpreter" is what you'd expect if most hot samples are still in interpreted code. The document never reports what share of samples land in AOT-compiled functions. Some cited evidence also can't apply: `<script>` (`regs=77..80`) is never selected, so it can't be a `frame_backed` victim. AOT being slower than the interpreter on wall time for minisearch, delaunay and prettier points at costs at the AOT↔interpreter boundary, not codegen cliffs.

LLP 0005.006 sets the shipping policy as "compile profile-hot functions hottest-first", and `--aot-select <file.cpuprofile>` already exists. Separately, 18 of the 20 timers in `bench/real-apps.mjs` use `Date.now()` with only 3 samples. That's ±1 ms on exec times of 3–16 ms, so the async-sse, hono and react-tsx ratios are noise-level.

*Instead:* before any 0024.001 or 0024.003 RFC, run a gate on the 10 apps under three configurations: (a) `auto`, (b) profile-selected under the same 128 KiB budget, (c) whole-program `--aot` (the upper bound for current codegen). Report the share of samples in AOT code for each, and switch the timers to `performance.now()`. If (b) or (c) closes most of the 3.3%→2.00× gap, selection is the first RFC. If (c) is about the same as the interpreter, the codegen-cliff story is confirmed.

**2. Several stated mechanisms for 0024.001 and 0024.003 don't match the code.**
- **The register threshold is wrong.** `SCALAR_PROMOTE_MAX_REGS` is **48**, not 64 (`emit.rs:42`). Its comment says it was chosen to avoid safepoint spill bloat and quadratic register allocation in Clang. Under LLP 0004 Fork 2A, every safepoint must write all live registers back to `fp->regs`. A heavily-calling function like `Delaunator.update` with 81 promoted registers would spill at every call, so raising the threshold can make it slower.
- **The real cliff is a coupling.** `use_ool_helpers` is forced on whenever `frame_backed` is set (`emit.rs:204`). That is what turns off inline leaf calls (`emit_call.rs:87`), compact ICs (`emit_ic.rs:738`) and global LICM (`num_opt.rs:184`).
- **The exception handlers come from `for..of`.** `has_exception_handlers` doesn't block loop detection: counted loops are found regardless (`analyze.rs:520`). Every `for..of`, including the fast-array path, installs an IteratorClose handler (`crates/ibex-compile/src/stmt.rs:1023`). In minisearch's `recurse`/`atPrefix`, those handlers almost certainly come from `for (const key of node.keys())`, not a user `try`. The real lever is how `for..of` over built-in Map/Set iterators is lowered (handler region plus the `IterNext` slow path).
- **The slow-path counters can't explain the gaps.** graphql's `slow_get_val = 8,473` costs about 1–2 ms even at 100–200 ns each. That can't "dominate" a 7 ms gap.
- **Several "arity victims" aren't leaves.** `_addTriangle` calls `_link`, and robust-predicates' `orient2d` calls `orient2dadapt` on its slow path. Both fail the call-free requirement in `is_fast_leaf_candidate` (`fast_leaf.rs:149`) at any arity. Only `dist`, `circumradius` and `inCircle` actually benefit from wider arity.

*Instead:* rewrite 0024.001 as "decouple `use_ool_helpers` from `frame_backed`, plus pure leaves with 4–8 args". Rewrite 0024.003 around a time-attribution profile with buckets: AOT code, interpreter, builtins/runtime, GC, IC misses, and AOT↔interpreter transitions.

**3. 0024.002 tunes to the benchmark and misreads `j4-schema`.**
- `m-alloc-concat` is literally `s += (p[i & 3] + p[(i + 1) & 3]).length - 3` (`bench/workloads.mjs:285`). A `(a+b).length` peephole only helps that line.
- `j4-schema` runs **slower** under AOT (4.42 ms) than in the interpreter (4.19 ms), so its cost is runtime work, not redundant checks in the emitted code. The likely costs:
  - string-keyed `GetByVal`/`PutByVal` when building `out`
  - the polymorphic `shape[k](…)` call
  - `path + "." + k`, which builds two strings per field and is never read on the success path
- The document's open question is already answered: `fast_leaf` accepts `NewObjectWithBuffer`, `GetUpval` and `LoadCell` (`fast_leaf.rs:55-96`).

*Instead:* split 0024.002. Keep two small general fixes: an inline Latin-1 INLINE+INLINE concat (no out-of-line `ibex_try_add_str_fast` call), and dropping the redundant checks on a fresh literal within the same block. Move `j4` into the profile-first track.

**4. The target isn't tied to the project's bar.** `rules/RULES.md` and `NOT-DOING.md` set the bar at ≤ 1.0× **Hermes**, and "everything not required by that does not exist". `bun build --compile` is still JSC with all its JIT tiers, so Tier 3 compares a no-JIT engine with a JIT. The document has no Hermes column, so it can't show which items the bar requires. Also, Exact3 integration of `.ibx.ts` native C leaves is explicitly deferred in `NOT-DOING.md`, so 0024.000's native-codegen work has no Exact3 consumer before post-Beta.

*Instead:* add a Hermes column and an "Exact3-shaped?" tag per workload. Treat Bun as a stretch target, and justify any item that isn't Exact3-shaped in one line.

**5. The headline for 0024.000 (`k3` 12.2 → ~7.5 ms, "flipping the only loss") rests on an ablation that didn't isolate the compiler-only part.** The 7.24 ms result combined a pointer bump, `restrict` **and** `__builtin_expect`, which is a source-level branch hint. Pointer bump alone on the unchanged kernel was never measured. The `volatile`/`IBX_NOINLINE` barrier exists to keep FP ops inside the FPCR pin window (`emit_c_export.rs:239`), so only assumptions made inside the impl are available. I'd expect roughly 9–10 ms (the partial `assume + expect` ablation reached 9.11 ms) until a pointer-bump-only measurement shows otherwise.

## Directional questions

1. **Portfolio.** Put a measurement gate (issue 1) ahead of everything. Then:
   - **0024.000:** keep it as a separate lane, but pull the Farkas compile-time cliff out on its own. It's the clearest win.
   - **0024.001:** narrow it to the `use_ool_helpers` decoupling plus 4–8-arg pure leaves.
   - **0024.002:** drop the `.length` peephole and keep inline concat and fresh-literal check elision.
   - **0024.003:** yes, it's too broad. Replace it with a profile-first note whose candidate mechanisms are `for..of` over built-in iterators (handler plus `IterNext`) and the async/Promise construct path (`slow_construct = 18,334`). **Confidence: 80.**
2. **`frame_backed`.** Don't raise the threshold; it's 48, not 64. Base `use_ool_helpers` on code size and the text budget only, so frame-backed functions keep inline GetByVal, leaf calls and LICM. If needed, add loop-scoped promotion: keep loop-live registers in C locals inside safepoint-free loop bodies, as `loop_opt_emit.rs` already does around `live_at_loop_top`. This adds no `__TEXT` bloat. Measure the decoupling alone on `Delaunator.update` first. **Confidence: 70.**
3. **Concat peephole.** Not worth it; it fits one benchmark line. Do the general inline Latin-1 concat and same-block fresh-literal check elision. Check that the `CELL_STRING_EXT` tail-append covers the `s += x` accumulator inside AOT code (SSR and printers). **Confidence: 85.**
4. **`k3` without source changes.** Realistically about 9–10 ms from the `len <= INT32_MAX` assumption, dropping the `uint32_t` truncation, and a pointer-bumped, aligned `float*`. Whether Clang if-converts the bounce branch can't be controlled from the emitter. Reaching about 7.2 ms needs a branch hint or `-fprofile-use` on the emitted C (offline PGO, no JIT). `@ibx:allow(fma)` is a distraction: FMA didn't help in the `k6` ablation (8.27 vs 8.04 ms), and it puts the bit-exact invariant at risk. **Confidence: 70 overall; 80 on dropping fma.**
5. **The missed lever.** Profile-driven AOT selection, using the existing `--aot-select <cpuprofile>` and the policy LLP 0005.006 already specifies. After that, runtime and builtin paths (built-in iterator `for..of`, Promise/async, regexp, string building), because a no-JIT engine competes with JSC there rather than in codegen. **Confidence: 60** that selection is the single biggest lever; **85** that it has to be measured before 0024.001 or 0024.003 is scoped.
