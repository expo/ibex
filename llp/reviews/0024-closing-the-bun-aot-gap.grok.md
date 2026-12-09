# Panel Review — LLP 0024 (Pass 1, Blind)

- **Seat:** Seat 5 (wt 5) — Grok (`grok -p -m grok-4.7 --effort xhigh`)
- **Date:** 2026-12-08
- **Target:** `llp/0024-closing-the-bun-aot-gap.research.md`
- **Verbatim output:**

---

I'll review LLP 0024 against the code and the rules it cites, read-only, and check the load-bearing claims before answering the five questions.0024.000 is on solid ground. The Tier-3 plan is not: it raises an AOT ceiling that the measured hot functions mostly never reach, and it reads a report flag as a gate that does not exist.

## Fundamental issues

**1. Raising `frame_backed` / fast-leaf arity does not compile the functions that miss Bun.**
`SCALAR_PROMOTE_MAX_REGS` is **48**, not 64 (`emit.rs`), and that 48 is there to avoid quadratic Clang register allocation on large state machines. `frame_backed` is also `label_pcs.len() > 64`, so a higher reg cap still leaves a function frame-backed when the CFG is busy. The expensive part of that flag is the coupling: `use_ool_helpers` is forced on, and that turns off inline `GetByVal` / `GetById` and `GlobalLicm` (`emit_ic.rs`, `num_opt.rs`). Those probes do not need 81 scalar locals.

Fast-leaf widening does not cover this either. `is_fast_leaf_candidate` also requires no loops, no handlers, `code_len <= 112`, `<= 48` instructions, and `<= 24` regs. `Delaunator.update` (`regs=81`, `bytes=1956`) can never be a fast leaf. The leaf ABI is hard-wired to `a0,a1,a2` through the dispatcher. A fast leaf only runs when the **caller** was AOT-compiled.

On the configuration you measured (`--aot-select auto`, 128 KiB), a module with more than 96 functions does not seed `<script>` or the entry, keeps 48 functions, and name-pulls callees only up to 1024 bytes (`select.rs`). `update` at 1956 bytes is included only if it seeds itself (`call_count <= 12` and `code_len <= 2048`). AOT wall time is already worse than the interpreter on this app (50.1 ms vs 45.0 ms), which is what an AOT/interpreter trampoline looks like. I did not re-run `--aot-report`; the plan needs `aot_compiled` for `update`, `dist`, and `inCircle` before any ABI change.

Do this instead: leave the scalar cap at 48. Split `use_ool_helpers` off `frame_backed` so memory-backed functions keep inline `GetByVal`. For the geometry helpers, extend the compiler inlining LLP 0021.004 already settled, so the interpreter path speeds up when selection still refuses the giant function.

**2. `has_exception_handlers` is not why those loops stay unspecialized.**
In `report.rs` that string is attached to every AOT-compiled function that has any handler. It is not a switch `loop_opt` consults. `loop_unspecialized` means `detect_counted_loops` found nothing: it only matches straight-line single-block patterns and rejects any internal label (`loop_opt.rs`). MiniSearch `recurse` / `atPrefix` are recursive searches. Clearing a handler bit will not turn them into counted numeric loops. 0024.003, as written, would build the wrong pass.

Profile one cost (async `new Promise` / microtasks, or `slow_get_val`) and write the RFC around that measurement.

**3. The 2.00× Tier-3 gap is Bun’s FTL against an interpreter AOT barely moves, and the binding bar is Hermes.**
Section 2.3 says the 178 ms is FTL, and AOT saves 12 ms of exec over the interpreter (368 → 356). The quantified proposals do not add up to the other ~178 ms: 0024.000 is `.ibx.ts` only, 0024.001’s only numeric target is about 16–20 ms on Delaunay, and 0024.002’s numbers are `bench/run.mjs` alloc micros. `rules/NOT-DOING.md`, `rules/RULES.md`, and LLP 0000 set the bar at ≤ 1.0× Hermes. This baseline never places the 10 apps on that bar.

Keep 0024.000 as the work that matches a gap you measured and an ablation you falsified. Treat “match FTL on Prettier / MiniSearch / PostCSS” as out of scope for this portfolio.

The k3 volatile-pointer barrier, the Farkas-on-every-compile path (`certify_module` → `verify_module_t1`), and the fresh-`PutOwnBySlot` rechecks are real. `inline_prim_to_f64` is not the concat cost: it returns 0 immediately for a string tag (`dispatch_fast_inline.h`). `NewObjectWithBuffer` and upvalue loads are already legal fast-leaf ops, so that is not why `j4-schema` is slow.

## Directional questions

**1. Portfolio.** Keep 0024.000. Replace 0024.001’s ceiling/arity work with the `use_ool_helpers` split plus compiler inlining of pure numeric leaves, after `aot_compiled` is confirmed. Keep 0024.002 as inline Latin-1 nursery concat and fresh-literal init fusion, without redoing LLP 0021.004’s dead-literal elimination. Cut 0024.003 down to one profiled mechanism. Confidence: **80**.

**2. `frame_backed` under a 128 KiB budget.** Do not raise `SCALAR_PROMOTE_MAX_REGS`. Decouple `use_ool_helpers` so inline `GetByVal` / `GetById` stay in the function while registers remain in `fp->regs`. A label count above 64 still forces `frame_backed` no matter what the reg cap is. Confidence: **86**.

**3. `(strA + strB).length`.** Skip it as a headline. The general inline `CELL_STRING_INLINE` concat and the fresh-object init fusion are the app-facing wins; the length peephole is `m-alloc-concat`. Confidence: **84**.

**4. `k3` without editing the kernel.** Emit `len <= INT32_MAX` and the pointer bump inside `ibx_impl_nf_*`. The `bit-exact` volatile call sits outside that function (`emit_c_export.rs`), so it does not block those changes, and `ibx_canon_f32` can stay. That is the index-math win. The 7.24 ms figure was a rewritten loop with predicted branches; wall tests are data-dependent and will stay if-converted unless codegen emits the expect. Expect the ~9 ms class from the compiler alone. `@ibx:allow(fma)` fights `bit-exact` and does not address the branch. Confidence: **76**.

**5. Missed lever.** Select the functions the profile actually burns (LLP 0023’s cpuprofile path; this baseline used `auto`) and inline monomorphic numeric callees into the bytecode so the interpreter gains when the giant function stays out of the 128 KiB set. There is no single no-JIT pass that turns 356 ms into 178 ms. Confidence: **72**.
