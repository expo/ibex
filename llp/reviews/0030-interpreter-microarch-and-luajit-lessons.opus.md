# Panel Review — LLP 0030 Suite (Pass 1, Blind)

- **Seat:** Seat 4 (wt 4) — Opus (`claude -p --model opus --effort xhigh`)
- **Date:** 2026-12-10
- **Targets:** `llp/0030-interpreter-microarch-and-luajit-lessons.research.md`, `llp/0030.000`–`llp/0030.004`
- **Verbatim output:**

---

I read all six docs and checked their key claims against the code, the governing LLPs (0000, 0001, 0015, 0023) and the formal models. Three things I could not do: no build artifacts exist in this worktree, so I couldn't check the disassembly numbers directly; the bash allowlist blocked `git log`; and I didn't run any benchmarks.

## Verdicts

| Doc | Verdict |
|---|---|
| 0030 research | **REVISE** |
| 0030.000 NaN canonicalization | **REVISE** (soundness argument is incomplete; narrow the scope) |
| 0030.001 preserve_none + musttail | **REVISE** (direction is sound; the history and mode count need fixing) |
| 0030.002 VmState / layout / decode | **REVISE** (cut down to §2.3) |
| 0030.003 quickening + superinstructions | **REVISE** (drop Track A, keep Track B) |
| 0030.004 dual-number i32 | **DROP** (move to the research doc as considered and deferred) |

## Fundamental issues, most serious first

**1. 0030.000 Tier B trades a local, built-in safety rule for two system-wide rules that nothing enforces. A single miss is capability forgery.**
- **The change.** Today any value with `raw < FIRST_TAG_BITS` is a safe number. Every arithmetic write re-canonicalizes through `f64_to_u64`, and LLP 0001:65 makes "all NaNs = `0x7ff8…`" a foundation rule. Tier B instead needs two new rules:
  - No NaN with a payload may enter any register, from any source.
  - Every place that exposes raw bits must canonicalize, or results differ across CPUs and compilers. LLVM leaves the NaN sign unspecified, so this is not only an x86-vs-ARM issue.
- **The Tier C list is incomplete.** These sources also accept payloaded NaNs today, checking only `>= FIRST_TAG_BITS`:
  - Rust `Vm::unpack_small_value` (`vm.rs:1123-1135`).
  - ibex-seam `unpack_sv_fast` (`serde_fast.rs:447-459`).
  - DoubleArray element reads (`dispatch_obj.inc.c:73-74`, AOT `emit.rs:725`) are not listed at all.
- **The consequence is worse than the RFC says.** It gives `ETAG_EMPTY` as the example. But `OP_NEG` on `0x7ffb_8000_0000_00NN` produces a forged `ETAG_HOST_CAP`. On `0x7ffe_…` it produces a forged `PTAG_OBJECT`. That breaks LLP 0015's capability-unforgeability guarantee.
- **The proposed Z3 "Theorem 6" can't carry the weight.** Z3's floating-point theory has one abstract NaN. It cannot express payload propagation, so the guarantee actually rests on LLVM's NaN rules and the ISA, unstated.
- **The motivating numbers are a source grep.** "241 sites" is exactly the count of `f64_to_u64(` occurrences across 29 files, including Rust codegen strings. It is not a disassembly count. LLVM normally folds `d != d` after an int-to-double conversion, and `OP_LOAD_I8/I16/I32` and `OP_BIT_AND_I8_N` already skip canonicalization by hand.
- **Instead:**
  - First, run a measurement-only build where `f64_to_u64` is a plain `memcpy`. Withdraw if the gain is under the gate.
  - The real win is likely in AOT. It canonicalizes on every op even when `num_plan` has proven the values numeric (`num_opt.rs:372`), which puts the check on the loop's dependency chain. Keep proven-numeric AOT values as `double` locals and canonicalize only where they're boxed back into `uint64_t`. That keeps LLP 0001's rule and needs no new proof.
  - In the interpreter, do Tier A only, and only where disassembly shows LLVM isn't already folding it.

**2. 0030.003 Track A's core assumption fails: the quickened ops save almost nothing on the hit path.**
- **`ADD_NUM`** must keep both tag compares to detect a miss. That is exactly `OP_ADD`'s existing fast path (`dispatch_arith.inc.c:55-58`). And `OP_ADD_N` is a full `NUM_BINOP` with fallback (`dispatch.c:1079`), not a "pure double add".
- **`GetByVal`** already tests `CELL_ARRAY` first (`dispatch_obj.inc.c:55-80`).
- **`GetById8`** saves only the `kind_epoch` load, mask and compare, all from the same 16-byte `PicEntry` (`dispatch_shared.inc.c:364-366`). It also drops the `SV_EMPTY` check (`dispatch_abi.h:1158`), which would leak `ETAG_EMPTY` into registers.
- **Brunthaler's gains don't transfer.** They came from CPython's slot-dispatched generic ops, which ibex3 doesn't have.
- **Against that small saving, Track A adds real costs:**
  - Mutable per-VM bytecode copies.
  - Exception handling computes handler addresses from `fm.code` (`slow_calls.rs:552-569`), so a stale base becomes a wild jump.
  - A frame guard that blocks exactly the functions that get hot inside one long invocation.
- **It ignores an existing pipeline.** LLP 0023 §4 already feeds IC data offline (`--pgo-feedback` → `--aot-feedback`) and specializes monomorphic sites with no runtime code mutation, in line with RULES' "nothing generated at runtime" rule.
- **Instead:**
  - Drop Track A and keep Track B; I have no fundamental concern with Track B.
  - If Track A is retried, measure a ceiling first.
  - Then copy each function's code into a per-VM buffer when it is first verified (`modules_rt.rs:430-461`) and quicken in place. That removes both the swap and the frame guard.

**3. 0030.004 changes a foundation rule for a gain its cost model overstates.**
- **Blast radius.** It rewrites LLP 0001's "one number representation in registers". That touches about 300 `FIRST_TAG_BITS`/`is_number` uses across 53 files, plus the Verus, Z3, Lean and CBMC models.
- **The cost model is wrong.** VM registers live in memory (`regs[ip[n]]`), so every op already pays a load and a store. The GPR↔FPR move is one extra uop off the dispatch critical path, not a 2–4-cycle stall per op.
- **Integer loops are already covered.** Where it matters, AOT's proven `int64_t` specialization (`loop_opt_int.rs`) handles them.
- **It is a speculative spec.** Stage 1 is "ask the panel" and Stage 2 depends on four other RFCs; NOT-DOING bans specs like that.
- **Instead:** record it in the research doc as deferred. Name the evidence that would reopen it, such as a profile after 0030.001 showing int↔double conversion above a stated share of interpreter cycles.

**4. 0030.001 re-proposes a design the project already moved away from, and doesn't say why.**
- **The history is missing.** LLP 0000:72 and LLP 0001:116 record that the Phase-0 `[[clang::musttail]]` prototype was replaced by computed goto in production. The RFC doesn't mention this, why it happened, or what is different now (preserve_none? Clang version?). The research doc's own rule is not to repeat dead ends.
- **The evidence is static.** It cites stack-op counts and function size. The I-cache argument is wrong: Apple P-cores have a 192 KB L1I, and what matters is the hot working set, not function size.
- **It adds a third dispatch mode.** RULES says "delete, don't deprecate". If tail-call wins, CGOTO becomes untested dead weight.
- **Instead:**
  - Cite the Phase-0 result.
  - Confirm the `budget` spill on the loop back-edge in the disassembly of the specific hot handlers.
  - A/B "outline the cold paths and remove the `slow_*`/`sh_*` locals inside the existing CGOTO kernel" first; it is the same mechanism without a mode switch.
  - If tail-call lands, delete CGOTO and keep only tail-call plus the portable switch, which can call the same handler functions.

**5. 0030.002 §2.1 (VmState packing) solves a problem the hardware doesn't have.**
- **No cache misses to save.** An ~832 B struct touched on every call and allocation stays resident in L1D (128 KB on Apple, with 128 B lines, so about 7 lines). Touching five resident lines costs the same as touching one. Packing helps only with misses or false sharing, and neither applies.
- **§2.2 duplicates 0030.001**, and its branch-target-buffer reasoning comes from 2003-era predictors. Modern predictors handle a shared indirect jump well (Rohou, Swamy & Seznec, CGO 2015).
- **Instead:** drop §2.1 unless L1D-miss counters show otherwise. Fold §2.2 into 0030.001, or run it only if 0030.001 is withdrawn. Keep §2.3 (`rd_u32` decode) as a cheap micro-experiment.

## Research doc (0030)
The research doc inherits issues 1, 4 and 5: the 241 grep count and the cache-size claims are presented as disassembly findings, and the musttail history is missing. Three further changes:
- **Land gate:** add an A/A noise floor. 3–5 interleaved samples can't reliably resolve +1.5%.
- **Sequencing:** order by dependency, not by risk. 0030.002 §2.2 overlaps 0030.001, and 0030.000 and 0030.004 both redefine the NaN/number tag space.
- **Process:** require a ceiling-first experiment before any work that touches soundness.
