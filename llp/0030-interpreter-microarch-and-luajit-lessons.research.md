# LLP 0030: Interpreter Microarchitecture, LuaJIT Lessons, and CPU-ISA Wins

**Type:** Research
**Status:** Implemented (2026-12-10; Pass 1 [5/5] + Pass 2 [4/5] blind panel reviews complete; all surviving ideas empirically A/B tested on `darwin/arm64` against `0f23c69`; winning changes landed, non-winning hypotheses withdrawn with measured receipts)
**Systems:** VM, Bytecode, AOT, Verification
**Author:** Charlie Cheever
**Implementer:** Antigravity / Charlie Cheever
**Date:** 2026-12-10
**Revised:** 2026-12-10 (Recorded complete empirical outcomes across 9 isolated A/B experiments + final end-to-end receipts vs `0f23c69`: landed `0030.001` Phase A `&budget` escape fix, `0030.002` §2.2 4-way narrow `*8` de-aliasing, `0030.000` Step 3 `BoxedDoubleCell` NaN ingress hardening, and `0030.003` Track B `Opcode::IncDec` superinstruction; withdrew `0030.000` Step 2 AOT unboxed chains, `0030.001` Phase B `preserve_none`+`musttail`, `0030.002` §2.1 `VmState` packing & §2.3 `rd_u32` decode, `0030.003` Track A quickening/PIC-sentinel, and `0030.004` `ETAG_I32`.)
**Related:** LLP 0000, LLP 0001, LLP 0004, LLP 0005.002, LLP 0015, LLP 0023, LLP 0028, LLP 0028.000

---

## 1. Summary & Question

Following PRs #5, #6, and #7 (`0f23c69`), this research LLP evaluated ideas from the interpreter/VM/compiler/CPU-ISA literature and the LuaJIT 2.0 ARM64 source (`vm_arm64.dasc`, `lj_bc.h`, `lj_dispatch.h`, `lj_obj.h`) against `ibex3`'s non-JIT execution tiers (interpreter + C11 AOT), subjected all five sub-RFCs (`0030.000`–`0030.004`) to two blind multi-family panel passes (`llp/reviews/0030-*.md`), and empirically A/B tested every surviving hypothesis against an explicit A/A noise floor.

*(An optional JIT remains out of scope here per `rules/NOT-DOING.md` and is being explored separately.)*

---

## 2. Final Land-or-Withdraw Scorecard (`darwin/arm64`, vs `0f23c69`)

**Measured A/A noise floor (`0f23c69` vs `0f23c69`):** 21-Kernel interp `+0.39%`, V8-v7 interp `+0.27%`, Real Apps interp `-0.12%`, 21-Kernel AOT `-1.10%`.

| Sub-RFC / Experiment | Verdict | Measured Isolated A/B | Outcome & Lesson |
|---|---|---|---|
| **[0030.000](./0030.000-nan-canonicalization-elimination.rfc.md)** Step 1 (ceiling) | Informative | Interp V8-v7 `+1.2%` (`NavierStokes` `+7.5%`, `Crypto` `+6.6%`); AOT V8-v7 `+2.7%` (`Crypto` `+15.9%`) | Unchecked Tier B rejected 5/5 by panel (tag-forgery & determinism). |
| **[0030.000](./0030.000-nan-canonicalization-elimination.rfc.md)** Step 2 (AOT unboxed `double` chains) | **Withdrawn** | AOT `Crypto` **`+7.4%`**, but overall V8-v7 AOT `+0.5%`, Real Apps AOT `-0.25%` | Too narrow to justify 250 LOC of AOT complexity; withdrawn cleanly. |
| **[0030.000](./0030.000-nan-canonicalization-elimination.rfc.md)** Step 3 (`BoxedDoubleCell` NaN ingress hardening) | **Landed** | `+0 B` binary size, `0%` perf impact, **11/11 CBMC** proved canonical NaN | Closes latent `0x7ffb_8000_0000_00NN` ingress discrepancy across C (`(u << 1) > 0xffe0...`), Rust (`vm.rs`), `ibex-seam`, and `IBS0` validator. |
| **[0030.001](./0030.001-preserve-none-musttail-dispatch.rfc.md)** Phase A (fix 4 `&budget` escapes) | **Landed** | 21-Kernel interp **`+1.24%`** (`m-call0` `-4.7%`, `m-alloc-obj0` `-4.2%`), `+0 B` | Spotted by Fable in Pass 1; promotes `budget` from `[sp,#620]` to register `w5` in `INC_AND_JLESS_N`. |
| **[0030.001](./0030.001-preserve-none-musttail-dispatch.rfc.md)** Phase B (`preserve_none` + `[[clang::musttail]]`) | **Withdrawn** | 21-Kernel **`-3.22%`**, V8-v7 **`-5.8%`** (`7,071 → 6,661`), Real Apps **`-3.60%`** | Even with zero-prologue fast paths on hot ops, per-op functions add `stp x29, x30` prologues on ops containing any cold `bl` (`CALL*`/`NEW_OBJECT`/`GET_BY_VAL`) and hurt I-cache locality vs fixed `IBEX_USE_CGOTO`. Explains Phase 0 commit `1311181`! |
| **[0030.002](./0030.002-vmstate-packing-and-hot-handler-layout.rfc.md)** §2.1 (`VmState` cache-line packing) | **Withdrawn** | 21-Kernel `+0.85%`, V8-v7 interp `+0.7%`, Real Apps `+0.08%`, V8-v7 AOT `+0.1%` | Confirmed Fable & Opus prediction: 832 B `VmState` stays resident in Apple Silicon's 128 KB L1D; below gate for an AOT ABI bump. |
| **[0030.002](./0030.002-vmstate-packing-and-hot-handler-layout.rfc.md)** §2.2 (4-way narrow `*8` fast-path de-aliasing) | **Landed** | Combined w/ Phase A: 21-Kernel **`+1.60%`**, V8-v7 **`+1.5%`** (**`Richards` `+9.4%`**), `-16 B` | De-aliasing `GetById8`, `PutById8`, `Jmp8`, `JTrue8`, `JFalse8`, `JLess8`, `IncAndJLessN8` removes jump-to-shared-body overhead and boosts BTB separation. Extra de-aliasing (`LoadStr8/16`, `GetGlobalById8`, `GetByIdx`) regressed V8-v7 `-1.4%` and was reverted. |
| **[0030.002](./0030.002-vmstate-packing-and-hot-handler-layout.rfc.md)** §2.3 (`rd_u32(ip)` operand decode) | **Withdrawn** | 21-Kernel `+1.66%`, V8-v7 **`-0.6%`**, Real Apps **`-0.65%`** | Extra bitfield shifts/live registers offset saved `ldrb` uops on Apple Silicon's wide load pipelines. |
| **[0030.003](./0030.003-lazy-bytecode-quickening-and-superinstructions.rfc.md)** Track A (SMC quickening & PIC bit-31) | **Withdrawn** | Dropped pre-code after Pass 1 (5/5) + Pass 2 (4/4) panel reviews | Collided with `RealmTemplate`, 30+ `*ip` sites, `Pic4::default()` `shape_id == 0`, and 88 raw AOT `slot` reads. |
| **[0030.003](./0030.003-lazy-bytecode-quickening-and-superinstructions.rfc.md)** Track B (`Opcode::IncDec` superinstruction) | **Landed** | V8-v7 interp **`+2.1%`** (**`Crypto` `+10.4%`**, `DeltaBlue` `+5.5%`, `NavierStokes` `+3.1%`); AOT `Crypto` **`+4.6%`** | Directly driven by Step 0 dynamic bigram profile (`LOAD_ONE -> CALL_BUILTIN(550)` was #1 at `3.46%` of 10B V8-v7 ops + `NEG -> NEG` `2.8%`). |
| **[0030.004](./0030.004-dual-number-tagged-i32-registers.rfc.md)** (`ETAG_I32` dual-number registers) | **Withdrawn** | Dropped pre-code (4/5 panel DROP) | ~770 numeric-predicate sites across 144 files + 4 formal proof toolchains; reopen only if real-app CPU profile shows `f64↔i32` >10% of cycles. |

---

## 3. Step 0 Dynamic Opcode & Bigram Profile (`0f23c69`, Never Committed Instrumentation)

Measured dynamically across **10,056,779,186 executed ops** on V8-v7 and **147,751,471 executed ops** across all 10 real bundled apps:

- **V8-v7 top unigrams:** `MOV` (8.63%), `GET_BY_ID8` (8.61%), `GET_BY_VAL` (5.70%), `CALL_BUILTIN` (4.61%), `ADD` (4.25%), `LOAD_ONE` (3.70%), `MUL` (3.26%), `ADD_N` (3.03%), `LOAD_THIS` (3.02%), `RET` (2.94%), `NEG` (2.79%), `JMP8` (2.68%), `PUT_BY_ID8` (2.38%).
- **V8-v7 top bigrams:** **`LOAD_ONE -> CALL_BUILTIN` (3.46%)**, `CALL_BUILTIN -> MOV` (2.66%), `MOV -> GET_BY_VAL` (2.26%), `GET_BY_VAL -> ADD` (2.22%), `GET_BY_ID8 -> GET_BY_ID8` (2.07%), `MOV -> LOAD_ONE` (1.92%), `MUL_N -> ADD_N` (1.46%), `LOAD_THIS -> GET_BY_ID8` (1.42%), `NEG -> NEG` (1.39%), `NEG -> LOAD_ONE` (1.39%).
- **10 Real Apps top unigrams:** `GET_BY_ID8` (8.02%), `MOV` (6.12%), `GET_BY_VAL` (5.20%), `ADD` (4.81%), `LOAD_CELL` (3.94%), `JFALSE8` (3.80%), `JMP8` (3.55%), `LOAD_ONE` (3.15%), `RET` (2.76%), `JLESS8` (2.27%), `JSTRICT_EQ` (2.22%), `JTRUE8` (2.12%).
- **10 Real Apps top bigrams:** `MOV -> MOV` (1.82%), `LOAD_ONE -> ADD` (1.72%), `GET_BY_ID8 -> GET_BY_ID8` (1.52%), `ADD -> GET_BY_VAL` (1.16%), `ADD -> ADD` (1.03%).

---

## 4. Final Combined End-to-End Receipts (`0f23c69` vs Landed LLP 0030 Wins, Non-PGO `darwin/arm64`)

- **Binary size (`target/release/ibex3`):** `2,803,808 B → 2,803,824 B` (**`+16 B`**).
- **V8-v7 interp-512M (`N=5` interleaved):** **`6,782 → 7,018` (`+3.5%`)** — **all 8 sub-benchmarks up** (`Crypto` `+10.4%`, `Richards` `+5.9%`, `Splay` `+2.9%`, `NavierStokes` `+2.1%`, `DeltaBlue` `+1.7%`, `EarleyBoyer` `+1.7%`, `RegExp` `+0.7%`, `RayTrace` `+0.2%`).
- **21-Kernel interp (`N=7` interleaved):** Exec+Micro geomean **`1.0190×` (`+1.90%`)** (`j4-schema` `-5.3%`, `j1-2shape` `-4.1%`, `m-alloc-closure` `-3.4%`, `j1-4shape` `-2.9%`, `m-alloc-obj4` `-2.8%`, `j5-gen` `-2.4%`, `m-call0`/`m-call3` `-2.3%`, `m-loop` `-2.2%`, `j1-1shape` `-2.1%`).
- **10 Real Bundled Apps interp (`N=7` interleaved):** geomean **`1.0045×` (`+0.45%`)** (`graphql-engine` `-2.3%`, `async-sse-pipeline` `-1.7%`, `spatial-delaunay-rbush` `-1.0%`, `react-tsx-native` `-0.9%`).
- **V8-v7 AOT-512M (`N=5` interleaved):** **`8,651 → 8,673` (`+0.3%`)** (`Crypto` `+4.5%`, `Richards` `+3.7%`, `Splay` `+2.4%`).
- **Verification:** Lean 4 `lake build` + `lean_differential` (4/4), CBMC (11/11 including strengthened canonical-NaN assertion on `unpack_sv`), `c_abi_parity` (2/2), `cargo test` across `ibex-bc`, `ibex-compile` (88/88), `ibex-vm`, `ibex-aot`, `ibex-seam`, `conformance.mjs` (73/73 + GC stress + AOT UBSan), `real-libs.mjs` (5/5), `test262-core.mjs` (107/107), `cargo clippy`, `./ref-check`, `caps.mjs`, `issue.mjs check` — **ALL GREEN**.
