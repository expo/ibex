# LLP 0030: Interpreter Microarchitecture, LuaJIT Lessons, and CPU-ISA Wins

**Type:** Research
**Status:** Revised (2026-12-10; Pass 1 [5/5: Neon, Fable, Astra, Opus, Grok] + Pass 2 [4/5: Neon, Fable, Astra, Opus; Seat 5 Grok timed out after 12m in Pass 2] blind panel reviews complete — ready for empirical A/B execution across `0030.000`–`0030.003`; `0030.004` withdrawn)
**Systems:** VM, Bytecode, AOT, Verification
**Author:** Charlie Cheever
**Implementer:** Antigravity / Charlie Cheever
**Date:** 2026-12-10
**Revised:** 2026-12-10 (Folded Pass 1 blind 5-seat panel findings: dropped `0030.004` `ETAG_I32` [4/5 DROP]; dropped `0030.003` Track A mutable quickening [5/5 consensus] and replaced with dynamic-profile-first Track B + zero-SMC PIC slot encoding; fixed `0030.001` to first fix the 4 `&budget` pointer escapes spotted by Fable [verified in Clang ARM64 asm] before A/B testing `preserve_none` + `[[clang::musttail]]` against that fixed baseline and citing LLP 0001's Phase 0 `musttail` history; narrowed `0030.000` to ceiling-first measurement + AOT `num_plan` unboxed `double` chains keeping single canonical NaN `0x7ff8_0000_0000_0000` intact with zero tag-forgery or Z3 proof-model risk; fixed `0030.002` `OP_MOV` 3-byte misstatement and `IBEX_AOT_ABI_VERSION` bump; added A/A noise floor to the land-or-withdraw gate.)
**Related:** LLP 0000, LLP 0001, LLP 0004, LLP 0005.002, LLP 0015, LLP 0023, LLP 0028, LLP 0028.000

---

## 1. Summary & Question

Following PRs #5, #6, and #7 (`0f23c69`, pushing non-PGO AOT V8-v7 to `8,763` and full-AOT real-app throughput `+14.1%` geomean), this research LLP evaluates:

> *"Which ideas from the interpreter/VM/compiler/CPU-ISA literature and the LuaJIT 2.0 ARM64 source (`vm_arm64.dasc`, `lj_bc.h`, `lj_dispatch.h`, `lj_obj.h`) yield real, measurable speedups on `ibex3`'s non-JIT execution tiers (interpreter + C11 AOT) across iOS, macOS, and Linux — without weakening formal proofs, cross-arch determinism, binary size, or the 1,500-line source cap?"*

*(An optional JIT is explicitly out of scope here per `rules/NOT-DOING.md` and is being explored separately.)*

---

## 2. Pass 1 Blind 5-Seat Panel Synthesis (`llp/reviews/0030-*.md`)

Five seats across four model families reviewed `0030` and `0030.000`–`0030.004` blind against `HEAD` (`0f23c69`):

| Doc | Neon (wt 1) | Fable (wt 2) | Astra (wt 3) | Opus (wt 4) | Grok (wt 5) | Final Direction |
|---|---|---|---|---|---|---|
| **0030 research** | REVISE | REVISE | REVISE | REVISE | REVISE | Revised with A/A noise gate, dynamic profile first, Phase 0 history |
| **0030.000** (NaN canon) | REVISE | REVISE | REVISE | REVISE | REVISE | **Ceiling-first + AOT unboxed `double` chains** (preserve single canonical NaN!) |
| **0030.001** (dispatch) | READY | REVISE | READY | REVISE | READY | **Step 1: fix `&budget` pointer escape; Step 2: A/B `preserve_none`+`musttail`** |
| **0030.002** (layout/decode) | READY | READY | READY | REVISE | READY | **Independently A/B §2.1 `VmState`, §2.2 narrow fast paths, §2.3 `rd_u32`** |
| **0030.003** (quickening/super) | REVISE | REVISE | REVISE | REVISE | REVISE | **Drop Track A (SMC); dynamic-profile Track B + zero-SMC PIC encoding** |
| **0030.004** (dual-num `ETAG_I32`) | DROP | DROP | READY | DROP | DROP | **WITHDRAWN (4/5 DROP)** — recorded below with reopen trigger |

### Key Panel Corrections Verified Directly on `HEAD` (`0f23c69`)

1. **Fable's `&budget` escape diagnosis (verified in Clang 21 ARM64 asm!):**
   `dispatch.c` passes `&budget` to 4 cold helper calls (`ibex_try_proxy_set_fast` at `:1294`, `ibex_try_array_hof_fast` at `:1373`, `ibex_try_array_sort_fast` at `:1384`, `ibex_dispatch_call_aot` at `:1422`). Taking the address of `budget` forced Clang to keep `budget` on the stack (`[sp, #620]`) across the entire computed-goto CFG! Copying `budget` through a block-local `uint32_t _tb` at those 4 cold sites immediately promotes `budget` into register `w5` in `OP_INC_AND_JLESS_N` (`subs w5, w5, #1`) — **a 4-line fix that must be baselined BEFORE crediting `preserve_none` + `musttail`!**
2. **Unanimous 5/5 soundness rejection of unchecked Tier B NaN canonicalization (`0030.000`):**
   - Multiple ingress paths only check `< FIRST_TAG_BITS` (`vm.rs:1129`, `serde_fast.rs:453`, `snapshot_validate.rs:473,501`, `DoubleArrayCell`, AOT `loop_opt_typed.rs:272,800`), so dropping canonicalization on `OP_NEG`/AOT creates a `T1b`/plain-JS tag-forgery primitive (`0x7ffb_8000_0000_00NN` → `ETAG_HOST_CAP`).
   - Z3 `QF_FPBV` has one abstract NaN and cannot prove hardware payload propagation; allowing both `0x7ff8...` and `0xfff8...` breaks cross-arch determinism and `AotLoopModel.lean` / `LLP 0001`.
   - On Apple Clang 21 `-O3`, Tier A (`(double)(int32_t)` through `f64_to_u64`) already folds away `fcmp`/`csel` cleanly.
   - **Opus's superior alternative:** Run a measurement-only ceiling probe first; then exploit `num_opt.rs` in **AOT** to keep proven-numeric chains as unboxed C `double` locals and canonicalize ONLY at box boundaries (preserving the single canonical NaN `0x7ff8_0000_0000_0000` everywhere!).
3. **Unanimous 5/5 rejection of Track A mutable bytecode quickening (`0030.003`):**
   - Collides with `RealmTemplate` pointer arithmetic (`realm_template.rs:629-630`), 30+ `*ip == OP_*` / `OP_LENGTHS[*ip]` sites, shared AOT/interp `Pic4` mutation (`insert_pic`, `invalidate_all_pics`), re-entrant `saved_ip` / `cur_ip`, and `LLP 0002` verifier soundness — while saving only ~2 instructions on `GetById8` and 0 on `OP_ADD`.
   - **Fable's zero-SMC alternative:** encode non-`PIC_OWN_INLINE` entries so the existing `slot < icap` check rejects them (same saving, 0 mutable bytecode), plus run the **dynamic unigram/bigram profiler first** to guide Track B superinstructions!
4. **4/5 DROP on `0030.004` (`ETAG_I32`):**
   - ~770 numeric-predicate sites across 144 files (including embedders `ibex-seam`, `ibex-standalone`, `ibex-web-core`), 4 formal toolchains (Verus, Lean, Z3, CBMC), dual canonicalization complexity across `===`/`Object.is`/hashing/OSR, and direct conflict with `NOT-DOING.md` (hot integer compute belongs in `ibex-aot` `loop_opt_int.rs` and `.ibx.ts`).
   - **Withdrawn and recorded here as an explicit non-goal.** Reopen trigger: post-`0030.001` CPU profiles on real apps (not microbenchmarks) showing `f64↔i32` conversion exceeding 10% of total interpreter cycles.
5. **Hardware & history accuracy fixes (corrected in Pass 2 per Opus):**
   - Apple Silicon P-cores have 192 KB L1I and 128 KB L1D (128 B cache lines); small mobile ARM cores (Cortex-A55/A76) have 32–64 KB L1I.
   - Cite `LLP 0001 §3.4` (`0001-ibex3-vm-architecture.rfc.md:116`) and commits `081e856` → `1311181` (2026-12-02): Phase 0 (`081e856`) **already used `preserve_none` + `musttail`**, and was replaced by `IBEX_USE_CGOTO` in `1311181` on the same day. What changed since Phase 0 is strictly that `ibex_dispatch_enter` grew to ~26K instructions AND acquired the `&budget` pointer-escape spill.
   - Pass 2 also caught `0030.003` Track A's `Pic4::default()` `shape_id == 0` empty-entry bug (Neon), the 88 raw `PicEntry.slot` AOT/runtime sites (Opus), and the missing `IBEX_AOT_ABI_VERSION` bump (Astra, Fable) — because fixing `shape_id == 0` requires adding `sh != 0u` right back onto the hot path, **Track A of `0030.003` is dropped entirely** in favor of pure dynamic-profile-driven Track B superinstructions!
   - Pass 2 (Fable) also noted that Ubuntu CI uses Clang 18 (pre-`preserve_none`), so `IBEX_USE_CGOTO` MUST stay as fallback if `preserve_none` ever lands.

---

## 3. Revised Active Portfolio & Execution Order

Executed in dependency order, starting with the dynamic profile and cheapest baselines first:

| Step | Sub-RFC | Action |
|---|---|---|
| 0 | **Dynamic Profiler** | Run temporary instrumented dynamic unigram + bigram profile across V8-v7, 21-kernel, and real apps to rank real hot spots (never committed). |
| 1 | **[0030.001](./0030.001-preserve-none-musttail-dispatch.rfc.md)** | **Phase A:** Fix the 4 `&budget` pointer escapes in `dispatch.c` and re-baseline. **Phase B:** Prototype `preserve_none` + `[[clang::musttail]]` (with narrow `*8` fast-path de-aliasing folded in) and A/B against Phase A. If it wins cleanly, replace `IBEX_USE_CGOTO` (keeping portable `switch`, per `RULES.md` "Delete; don't deprecate"); otherwise keep Phase A if it wins and withdraw Phase B. |
| 2 | **[0030.002](./0030.002-vmstate-packing-and-hot-handler-layout.rfc.md)** | Independently A/B §2.1 `VmState` cache-line packing (bumping `IBEX_AOT_ABI_VERSION` to `5`), §2.2 narrow `*8` fast-path de-aliasing (if not already folded into `0030.001`), and §2.3 `rd_u32(ip)` on `>= 4`-byte hot opcodes. Keep only individually-winning parts. |
| 3 | **[0030.000](./0030.000-nan-canonicalization-elimination.rfc.md)** | First run a **measurement-only ceiling probe** (plain `memcpy` for `f64_to_u64` in interp and AOT) to see the upper bound. If meaningful, implement **safe, single-canonical-NaN** optimizations: (a) AOT `num_opt` unboxed `double` chains canonicalizing only at box/store boundaries (zero proof change, zero forgery risk!), and (b) explicit `f64_to_u64_non_nan` only where disassembly confirms Clang missed folding. Also tighten `BoxedDoubleCell` NaN ingress (`vm.rs:1129`, `dispatch_abi.h:613`, `serde_fast.rs:453`) as a pure hardening win. |
| 4 | **[0030.003](./0030.003-lazy-bytecode-quickening-and-superinstructions.rfc.md)** | Track A dropped (Pass 2: `Pic4::default()` `sh != 0` guard + 88 raw AOT `slot` reads erase the micro-win). Execute **Track B**: dynamic-profiled fused superinstructions from Step 0 if any pair clears ≥ 2.5% dynamic ops. |
| — | **[0030.004](./0030.004-dual-number-tagged-i32-registers.rfc.md)** | **Withdrawn** (4/5 panel DROP). |

---

## 4. Empirical A/A Noise Floor & Land-or-Withdraw Gate

- **Measured A/A noise floor (`0f23c69` vs `0f23c69`, `darwin/arm64`):**
  - 21-Kernel interp (`N=7`): Exec+Micro geomean **`1.0039×` (`+0.39%`)** (note: `j4-schema` has high individual jitter `-14.2%`, others within `±2%`).
  - V8-v7 interp-512M (`N=5`): Overall Score `6,908` vs `6,927` (**`+0.27%`**, individual benchmarks within `±3.3%`).
  - Real Apps interp (`N=7`): 10-app geomean **`0.9988×` (`-0.12%`)** (individual apps within `±2.8%`).
  - **Effective geomean noise band:** `±0.4%` on geomeans (`±2–3%` on individual benchmarks). Therefore a geomean win **≥ +1.5%** (`> 3.5×` A/A noise) is cleanly distinguishable from noise.
- **Land bar:** A change lands **only if** its median delta exceeds `max(2 × A/A noise, +1.5%)` on its pre-declared target suite with **zero regression > noise** on any other suite, zero binary-size bloat out of proportion to the win, and 100% green `cargo test`, `c_abi_parity`, `conformance` (interp + `IBEX_GC_STRESS=1` + AOT UBSan), `real-libs`, `test262-core`, `./ref-check`, `caps.mjs`, and `issue.mjs check`.
- Every experiment (whether landed or withdrawn) records its exact measured A/B table in its sub-RFC.
