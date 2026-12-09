# Panel Review — LLP 0026 Suite (Pass 1, Blind)

- **Seat:** Seat 2 (wt 2) — Fable (`claude -p --model fable --effort xhigh --permission-mode plan`)
- **Date:** 2026-12-09
- **Targets:** `llp/0026-extending-ibex-lead-over-bun.research.md`, `llp/0026.000`–`llp/0026.003`
- **Verbatim output:**

---

# Blind panel review: LLP 0026 and sub-RFCs 0026.000–0026.003

All five documents are **REVISE**. None needs rejecting, but each has at least one blocker that the code or the saved baseline contradicts.

| Doc | Verdict | Main blocker |
|---|---|---|
| 0026 | REVISE | Headline claims contradicted by its own baseline JSON; Findings A and B misattributed |
| 0026.000 | REVISE | Success criterion is met by selecting nothing; filters name identifiers that don't exist |
| 0026.001 | REVISE | Turns the 4 MiB floor into a cap (GC thrash); lazy shims are about 30 KiB of bytecode |
| 0026.002 | REVISE | Wrapping-step lowering is unsound; the 7/10 target is unreachable with sound rules |
| 0026.003 | REVISE | Cache directory is untrusted yet replaces verification; `.o` key omits flags |

I read the sources and ran only the existing release binaries in check-only modes (`ibex3c --ibx --verify`, `--fix-dry-run`, `ibex build --no-emit`). No files were written, including no plan file.

## 0026 (research) — REVISE

1. **"Beats Bun across every runtime metric" is false.** In `history/2026-12-09-179a7af.json`, Bun wins S2a wall (12.7 vs 51.4 ms) and S2b wall (477 vs 1,941 ms plain64; 1,612 vs 3,843 ms plain128). Bun also wins S2b kernel CPU (84.6 vs 93.6 ms). The 2–4× streaming wall gap is the largest deficit in the file, and no sub-RFC addresses it.
2. **The noise floor is as large as the claimed leads.** The two Bun arms share a runtime yet differ on S1 (26.5 vs 18.8 ms), S3 spawn and sqlite (24.9/22.6 vs 18.4/15.0 ms) and S4 per tab (13.56 vs 11.34 MiB). `bun-aot-emitted` beats `ibex-leaves` on S4 (11.34 vs 11.51 MiB per tab). S2a, S3 and S4 are single-shot.
3. **Finding A's regression is not established.** Of the 19.9 ms S3 delta, 9.7 ms is in spawn and sqlite, which are host phases. "Wasted budget" would give parity with `ibex-leaves`, not a slowdown.
4. **Finding B is misattributed.**
   - The threshold is already adaptive: `gc.rs:1029-1032` sets 2× live with a 4 MiB floor.
   - The three "heavy" shims total 30,118 bytes of bytecode.
   - Half the S4 fleet is the idle-plus-repo-walk role, which was never profiled. By arithmetic those tabs sit near 11 MiB, about 5 MiB above cold idle.
   - The 4 MiB nursery (`gc.rs:27`) is never madvised; only the from-space is (`gc.rs:1041-1043`). I suspect that is the missing 5 MiB, but I could not measure it.
5. **Finding D is confirmed but incomplete.** I measured the compile phase at 570 ms, of which TypeScript is about 7 ms. `myers_diff.ibx.ts` alone takes about 0.6 s to certify standalone. The 420 ms link phase has no breakdown.
6. **Process.** `rules/RULES.md` requires an implementer and a date, and `NOT-DOING.md` requires naming the trade. Both are missing.

To reach READY:
- Correct the summary table and add the `bun-aot-emitted` column.
- Rerun with N ≥ 10 and report spread.
- Add a per-role footprint table (cold idle, idle plus walk, active).
- Either add the streaming wall gap as a candidate or record it as deliberately not done.
- Name implementers and dates.

## 0026.000 — REVISE

1. **Three filter names don't exist.** `__ibxTrap`, `__ibxCheckDisjoint` and `__ibex_seam_call` have zero hits in the SEAM emitters, standalone, AOT or VM crates. The real wrappers are `__ibxImpl`, `__ibxFns`, `__ibx_leaf` and similar.
2. **Criterion 2 is met by the empty-selection fast path.** "Matches `ibex-leaves`" holds when zero functions are selected, so it proves nothing.
3. **The hot loops stay unreachable.** `runS3` and `consumeSseStream` are async, so their loops live in `<driver>` units (`scope.rs:256`). Hop expansion matches by name and the seed gates cap call counts, so neither old nor new rules select them.
4. **The pre-cap is close to a no-op.** At 128 KiB, 2.5× budget ÷ 18 is about 17.8 KiB of bytecode against the existing 20,480-byte cap. The existing pre-cap at `select.rs:765-787` never fires for auto because it needs more than 48 candidates.
5. **The real build-time waste is a duplicate compile.** The final packed object measured at `select.rs:856` is discarded, then recompiled via `helpers.rs:140,197`.
6. **The ratio constant is fitted to one function.** With weights of 10 and 6 per op, `compute >= call_count * 16` excludes `walkSorted` by a thin margin.

To reach READY:
- Replace the name list with real identifiers, or a structural test.
- Reuse the last measured object instead of recompiling.
- Replace criterion 2 with a strict win over `ibex-leaves` at N ≥ 10. Add a profile-driven arm as the ceiling; if that cannot beat leaves, cut the RFC to the helper exclusion only.
- Attach the before/after selection diff for richards, fflate, acorn and markdown.

## 0026.001 — REVISE

1. **The formula is a regression.** `clamp(512 KiB, min(max_heap/2, 4 MiB))` caps what is today a floor. Once live external bytes exceed 4 MiB, the check at `external.rs:222-229` fires a major GC on every typed-array allocation over 16 KiB. The fix is three constants: `gc.rs:150`, `gc.rs:1031`, `gc_snapshot.rs:388`.
2. **The idle trigger never settles.** It tests total external bytes, not growth since the last GC. The harness holds 384 KiB live (`harness.ts:116-119`), so a parked tab would run a major GC every 250 ms forever.
3. **Idle GC will not lower `phys_footprint` as described.** Dropped buffers return to malloc, not the OS, and there is no `malloc_zone_pressure_relief` or `malloc_trim` anywhere in the crates. The nursery is not madvised either.
4. **Cut §2.3 (lazy shims).**
   - The harness statically imports fs, path, child_process, crypto and sqlite, so only `cli_utils` (20.6 KiB) would stay unloaded.
   - The module map is wrong: events, stream and timers live in `cli_core.js:677-684`, and it omits querystring, stream/web, tty and console (`cli_utils.js:542-548`).
   - Unconditional getters make `Object.hasOwn(modules, "node:crypto")` true on profiles without crypto.
   - The snapshot behaviour is left as an "or".
5. **Named APIs don't exist.** There is no `vm.collect_garbage()`, `external_bytes()` or `nursery_used()`; only `Vm::collect_major` (`vm.rs:1283`). `wait_next` parks at most 50 ms (`event_loop.rs:329`), not indefinitely.
6. **Criteria cannot be measured as written.** The 20% S4 target equals the spread between the two Bun arms. `totalCpuMs` excludes event-dispatch time, where the chunk arrays are allocated.

To reach READY:
- Reduce §2.1 to the floor change.
- Trigger idle GC on allocation since the last GC, then madvise the nursery and call malloc pressure relief.
- Delete §2.3.
- Gate on major-GC count and pause time from the existing telemetry, at N ≥ 10.

## 0026.002 — REVISE

1. **Soundness hole in §2.1.** `CountedFor` has a non-wrapping induction variable: int64 in C (`emit_c.rs:1397-1412`), `+=` in JS (`emit_js_stmt.rs:357`), exact add in the DBM (`verify_t1_loops.rs:488`). Treating `i = (i + K) | 0` "identically" certifies `terminates` for `for (let i: i32 = 0; i < n; i = (i + 2) | 0)`. With `n = 2147483647` the source wraps to −2147483648 and loops forever. The lowering is only safe when K ≤ C + 1 for `<`, or K ≤ C for `<=`; otherwise it must fall back to `while`.
2. **The 7/10 target is unreachable soundly.** Bare `+` on `i32` is exact-or-trap, and buffer lengths are only bounded by `I32_MAX` (`verify_t1.rs:641`). Two "valid" corpus files have feasible traps:
   - 03: `di + runLen` overflows at `di = 2147483400`, `runLen = 255`.
   - 08: `i + step` overflows at `i = 2147483646`, `step = 4`.

   A rule that accepted them would raise the score and still pass the 0/14 gate.
3. **§2.2.2 rests on a wrong guess.** IBX1012 is a deliberate ban ("Bare `/` and `%` are forbidden on `i32`/`u32` operands"). The existing fix already rewrites 06 to `imod(...)` and verifies clean. Cut it.
4. **§2.2.3 and §2.2.4 misplace the gap.** The invariant and `decreases` simulators run with an empty `LinFactStore` (`verify_t1_loops.rs:49,95,469,737`). User-invariant strengthening is DBM-only (`verify_summary.rs:762-794`). Three-variable guard facts never reach them.
5. **§2.1 is under-scoped.** A new limit offset touches every backend. The fueled path at `emit_c.rs:1257-1273` runs the body by trip count with no per-iteration test, so an off-by-C there is an out-of-bounds write.
6. **§2.2.1 is sound with fixes.** Three changes are needed:
   - Replace the witness: (lo=−1, hi=1) gives mid=0, which satisfies the bound. Use (−3, 1), which gives 2147483647.
   - Do not relax the overflow obligation on `lo + hi`.
   - Cover `lo + ((hi - lo) >>> 1)`.
7. **§2.3 changes policy without saying so.** The code labels `strengthen_requires` "WARNING: strengthens API contract" (`repair_packet.rs:482`). `--fix` applies only diagnostic edits and writes the file each round, even when the result still fails. The hoisted-bounds diagnostic for invalid 03 and 04 carries no bridge, so this is new logic rather than wiring.

Current checker output for the targeted files, and what a sound implementation of the RFC would yield:

| File | Actual failure today | After the RFC, soundly |
|---|---|---|
| 03 | Invariant, bounds, and two int-overflow residuals | Still fails (real trap) |
| 04 | No `decreases`; `i + 1` overflow in the test | Passes if the test is evaluated in 64-bit |
| 05 | No upper bound on `mid` | Passes |
| 06 | IBX1012 language ban; already one-step fixable | Only via a language change |
| 08 | `i + step` overflow, cascading | Still fails (real trap) |
| 09 | `decreases(hi - lo + 1)` shape unsupported (`verify_summary.rs:816-848`) | Passes |

That is 5/10 soundly, or 6/10 with the `%` language change.

To reach READY:
- Add the wrap side condition and negative corpus twins for it.
- Decide in a language LLP whether `+` under a comparison is evaluated exactly, or fix the 03 and 08 sources.
- Prefer auto-inferring `decreases` for the `for`-to-`while` fallback over extending `CountedFor`. Corpus 04's bounds already prove on that path.
- Cut §2.2.2.
- Make contract-changing fixes opt-in and transactional.
- Reset the target to what is reachable.
- Resolve every "or" in the design.

## 0026.003 — REVISE

1. **The cache is in the trusted base but the directory isn't trusted.** A Tier A hit skips verification and a Tier B hit links an opaque object. The "temp fallback" is a predictable shared path, and CI cache restores cross trust boundaries. Require an owner-only directory with an ownership check, drop the temp fallback, and bypass the cache for release builds.
2. **The Tier B key omits the flag vector and compiler fingerprint.** `-ffp-contract=off` and the rest are hardcoded at `lib.rs:1100-1115`. A future flag change would silently reuse stale objects. `-mcpu=native` keyed as the literal string breaks shared caches.
3. **The fingerprint options are unsound.**
   - `IBEX_BUILD_GIT_SHA` doesn't exist in the repo, and a git SHA misses dirty trees.
   - `(len, mtime)` fails under normalized mtimes.
   - "First/last pages" is not a content hash.

   Use a build-time hash of the `ibex-ts` sources, or a full executable hash.
4. **Hash and certify read the files separately.** The key is computed from one read and `check_and_certify_path` re-reads. An edit in between poisons the entry. Hash the linked source and call `check_and_certify_linked` on that same value; this also replaces §2.2.
5. **The 250 ms target is unsupported.** A warm compile would drop to about 10 ms, but the final link against the 16.5 MB runtime archive is uncacheable and unmeasured. The interp arm already spends about 200 ms outside compile.
6. **Missed root cause.** One kernel dominates the compile phase. Profiling the verifier and certifying leaves in parallel would help cold builds and `ibex3c --verify` with no cache risk.
7. **Smaller gaps.**
   - Corrupt objects are undetectable before link, so store a digest.
   - There is no eviction policy.
   - The key should hash the full emit-options structs.
   - `leaf_idx` in the prefix (`native_resolver.rs:189-190`) makes keys depend on import order.

To reach READY: add the directory trust model, fix both keys, close the read race, measure the link step, and set the target from that.

## Suggested order

1. Fix the benchmark's repetition and attribution.
2. Land the 0026.001 floor change.
3. Land 0026.003 with the trust model.
4. Land a trimmed 0026.002 (05, 09, and the comparison-semantics decision).
5. Do 0026.000 last, after a profile-driven arm shows selection can win at all.
