# Panel Review — LLP 0024 (Pass 1, Blind)

- **Seat:** Seat 2 (wt 2) — Fable (`claude -p --model fable --effort xhigh`)
- **Date:** 2026-12-08
- **Target:** `llp/0024-closing-the-bun-aot-gap.research.md`
- **Verbatim output:**

---

**Verdict:** the measurements are worth having, but the portfolio should not go to RFCs as ordered. I have four fundamental concerns. I ran no benchmarks; everything below comes from reading the code and prior LLPs.

## Fundamental issues

### 1. The "AOT ≈ interpreter" finding is a known selection/budget effect, not evidence for the codegen cliffs

- **Prior data:** LLP 0007.023 already recorded 0% speedup at `--aot-select auto --aot-text-budget-kb 128` on `spatial-delaunay-rbush` (37 ms vs 37 ms interpreter), with full AOT at 26–30 ms. LLP 0007.024 has full AOT at 27 ms for spatial and 55 ms for minisearch.
- **Why it matters:** full AOT includes the arity cap and a frame-backed `Delaunator.update`, so current codegen already reaches about 27 ms. With no full-AOT arm in this doc, 0024.001's "40 → 20–24 ms" cannot be attributed to the cliffs.
- **Method:** Root Causes 1–2 are rated "High" on code reading alone, the same kind of hypothesis §3.1 falsified twice. Three specifics do not hold:
  - `SCALAR_PROMOTE_MAX_REGS` is 48, not 64 (`crates/ibex-aot/src/emit.rs:42`); 64 is the label-count threshold.
  - Fast leaves admit no call ops and no `PutByVal` (`fast_leaf.rs:39-118`). Going by upstream delaunator source (I did not read the bundle), `orient2d` calls `orient2dadapt` and `_addTriangle` stores to typed arrays and calls `_link`, so both stay rejected at any arity.
  - The open question in Root Cause 2 is already answerable: `NewObjectWithBuffer` and `GetUpval` are allowed in fast leaves.

**Instead:** before any AOT RFC, run interpreter / auto@128 / PGO-select@128 / full AOT on the 10 apps, with a native sampling profile bucketed into AOT code, interpreter dispatch, runtime builtins and GC. Then run two cheap ablations: 48 → 128, and dropping `frame_backed ||` from `use_ool_helpers`.

### 2. More per-pattern AOT fast paths is the wrong approach for a 2× gap

- **Residual gap:** even full AOT is about 1.9× Bun on spatial and 2.4× on minisearch.
- **History:** LLP 0007 ran 25 waves of this kind, and LLP 0023's PGO feedback bought 5.7%.
- **Shared cost:** the Tier 2 losses are slow in the interpreter too (`m-alloc-obj4` 11.9 ms, `m-alloc-concat` 16.8 ms), and `.ibc` is the shipping artifact.

**Instead:** fix these in the bytecode and shared runtime so both tiers gain. For example, one object-literal op that allocates and initializes from a register window, rather than AOT-side fusion of two ops. The bytecode has no compatibility constraint.

### 3. The baseline cannot adjudicate the effects the RFCs will chase

- **Not reproducible:** `bench/real-apps.mjs` runs `bun <bundle>`, not a compiled binary, and has no RSS or interleaving. Only `bench/run.mjs` uses `--compile`, so Tiers 1 and 3 came from uncommitted harnesses.
- **Resolution:** Tier 3 exec is one integer-millisecond `Date.now()` pass per process. LLP 0023 reports the same suite at 367–533 ms across same-day runs, so a 3.3% delta is inside the noise.
- **Unexplained drift:** `k3-physics-aos` is 12.22 ms here against 9.34 ms in LLP 0020.025 §7, and §3.1 uses three other "orig" values (10.70–11.38 ms). If that is a regression, bisecting it is the cheapest fix available.
- **Count mismatch:** §2.2 says 13 wins and 8 losses but names 14 wins and lists 7 losses.

**Instead:** commit the harness and JSON with the doc, time repeated in-process iterations with a sub-millisecond clock, and explain the k3 drift first.

### 4. No finish line, and the largest gap is unmeasured

- **Target:** the binding bar is Hermes, which is already met. The doc has no Hermes column, target ratio, implementer or date, which makes it the open-ended loop `rules/RULES.md` bans.
- **Build time:** the title promises build-time gaps, but Tiers 2–3 report no `ibex3c --aot` compile times. Prior LLPs record 21.9–40 s for profile-selected AOT at 128 KiB and 66–83 s for full AOT, against roughly 85–100 ms for Bun. That gap decides whether raising the budget is even viable.

**Instead:** state a target (for example, 10-app exec ≤ N× Bun at a named budget and compile time) and add compile-time columns.

## Directional questions

1. **Decomposition: no, re-order it.** Confidence 75 on the re-ordering; 85 that 0024.003 should not exist as written.
   - Run the attribution experiment first.
   - Re-home 0024.002 at the bytecode and shared-runtime level.
   - Reduce 0024.001 to the two ablations, then decide.
   - Keep only the Farkas compile-latency fix from 0024.000; it serves the edit loop regardless of Bun.
   - Split 0024.003 into single mechanisms, each with its own profile.

2. **`frame_backed`: do not raise the constant.** Confidence 65.
   - Decouple `use_ool_helpers` from `frame_backed`; one is a code-size decision, the other a spill-cost decision.
   - Gate promotion on a liveness-based spill estimate (sum of live registers over safepoints) rather than register count, keeping the cap for async and generator bodies.
   - Check the text delta with `--aot-text-report`.

3. **`(a + b).length` peephole: no.** Confidence 85. Only `m-alloc-concat` discards the string. Make the shared short-concat path fast instead; the interpreter loses there too.

4. **k3: expect at most about 10% from the compiler alone.** Confidence 65.
   - LLP 0020.025 measured a hand-written typed-struct C loop at 9.41 ms against 9.50 ms, so pointer-bump and aligned loads are worth roughly 1%.
   - The win is branch prediction, and `unlikely()` already exists in the language, so that part is a benchmark-source edit and should be labelled as one.
   - `@ibx:allow(fma)` is a distraction (confidence 85): JSC does not fuse either, so FMA does not explain the loss to Bun.

5. **Biggest missed lever: selection and budget policy first, then the shared runtime.** Confidence 60. Full AOT is already measured at 18–27% faster on the two apps with data. Beyond that, the lever is the shared runtime (strings, Map/Set, Promise machinery, allocation), because the Tier 3 exec windows are 3–51 ms single-shot, where Bun is unlikely to be running mostly FTL code. I cannot rank these further without the bucketed profile from issue 1.
