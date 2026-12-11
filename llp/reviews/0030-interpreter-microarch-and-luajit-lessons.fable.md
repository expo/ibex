# Panel Review — LLP 0030 Suite (Pass 1, Blind)

- **Seat:** Seat 2 (wt 2) — Fable (`claude -p --model fable --effort xhigh`)
- **Date:** 2026-12-10
- **Targets:** `llp/0030-interpreter-microarch-and-luajit-lessons.research.md`, `llp/0030.000`–`llp/0030.004`
- **Verbatim output:**

---

**Verdicts**

| Doc | Verdict |
|---|---|
| 0030 research | REVISE |
| 0030.000 NaN canonicalization | REVISE |
| 0030.001 `preserve_none`/musttail | REVISE |
| 0030.002 VmState packing / de-aliasing / `rd_u32` | READY |
| 0030.003 quickening + superinstructions | REVISE |
| 0030.004 dual-number `ETAG_I32` | DROP |

The worktree has no `target/` directory, so I could not check the disassembly figures (83,812 B, spill counts); everything below is from source.

## 1. 0030.000 Tier B is unsound in AOT, and its proof plan cannot work

**Issue.** Tier B assumes both operands come from canonical registers. In AOT typed loops, raw typed-array doubles flow straight into unboxed `_d` locals (`loop_opt_typed.rs:272`, `:800`). They pass through arithmetic and are only canonicalized at box time (`:253`, `:288`, `:353`, `:403`). That box-time `f64_to_u64` is the only barrier today.

**Why fundamental.**
- **Forgery from plain JS:** write `0xfffe_0000_xxxxxxxx` through a `Uint32Array` view, then `sum += f64[i]`. The `fadd` propagates the payload, and an unchecked box puts a forged `PTAG_OBJECT` or `ETAG_HOST_CAP` in a register.
- **Local proof becomes global:** Z3 Theorem 3 and CBMC proofs 6–7 each prove `< FIRST_TAG_BITS` at one boundary. The RFC swaps that for a whole-program "zero-payload NaN" invariant that nothing in `formal/` checks.
- **"Theorem 6" is not provable in QF_FPBV:** SMT-LIB floating point has one abstract NaN and no payload propagation, so the theorem would have to assume its conclusion.
- **NaN sign becomes observable:** it would vary by architecture and compiler (LLVM leaves it unspecified). It reaches `Float64Array` bytes, `BoxedDoubleCell` bytes, and replay logs (`NumberBits(u64)`, LLP 0014.003:55). The RFC leaves this as "unless … canonicalize".

**Instead.**
- Land Tier A only, after confirming it changes codegen; Clang likely already folds `d != d` after an int-to-double conversion.
- If Tier B survives, restrict it to interpreter `+ - * /` handlers that read both operands from registers.
- Keep full canonicalization at every AOT or fused box site, and at every store or serialize site.
- Record the hardware and LLVM NaN behaviour as a trusted-base assumption, not a theorem.

## 2. 0030.001 misdiagnoses the `budget` spill; a few-line fix comes first

**Issue.** `ibex_dispatch_enter` passes `&budget` to three functions in other translation units (`dispatch.c:1294`, `:1373`, `:1384`). An address-taken local cannot be promoted to a register across the indirect dispatch. That alone explains the load-decrement-store on every backedge; no register-pressure story is needed.

**Why fundamental.**
- The headline symptom justifies a re-architecture of roughly 3,600 lines of handlers, which the RFC sizes at "~400 LOC".
- The A/B would credit tail calls with a win that copying through a block-local temporary at three call sites would capture.
- LLP 0001 §3.4 (line 116) says computed-goto *superseded* a Phase 0 `[[clang::musttail]]` prototype. The RFC never mentions this or what has changed since.
- The I-cache argument compares whole-function size with a hot subset, and Apple P-cores have a 192 KB L1I, not 32–64 KB.

**Instead.**
- Fix the escape, re-disassemble, and re-baseline.
- Only then prototype tail calls against the fixed baseline, stating why the earlier prototype was dropped.
- If it wins, delete the computed-goto mode rather than keep three ("Delete; don't deprecate").

## 3. 0030.003 Track A removes overhead that is mostly not there

**Issue.**
- **`OP_ADD_NUM`:** `OP_ADD`'s first branch is already the pure numeric add (`dispatch_arith.inc.c:54-59`), identical to `NUM_BINOP`. The quickened version saves nothing.
- **`GET_BY_ID8_OWN_INLINE`:** it removes only the `kind_epoch` load, mask and one predicted branch (`dispatch_shared.inc.c:364-366`). Tag, cell, shape, bounds and unpack all remain.
- **`CALL1`:** the motivating example has no quickened opcode in the design.

**Why fundamental.**
- The cost is a mutable code copy, against LLP 0001's immutable-`.ibc` premise and the RULES line on runtime generation.
- It turns clean mmap pages into dirty heap.
- About 30 sites re-decode `*ip == OP_GET_BY_ID8` and similar to pick operand layout, and would silently mis-decode a quickened byte.

**Instead.**
- Run Track B's dynamic unigram/bigram profile first; it is the missing evidence for the whole portfolio.
- For GetById/PutById, encode the non-`OWN_INLINE` kinds so the existing `slot < icap` check rejects them. That gives the same saving with no self-modifying code.
- Drop Track A unless the profile shows a site class this cannot reach.

## 4. 0030.004 is the wrong problem for this repo

**Issue.** Its target class (crypto, bitwise, index loops) is what NOT-DOING assigns to AOT or Rust. The RFC admits it does not commit to building it, which runs into "no speculative specs".

**Why fundamental.**
- Number-predicate sites appear about 770 times across 144 files.
- 168 are open-coded in C, and 59 sit in AOT emitters that generate C.
- They extend into embedder crates (`ibex-seam`, `ibex-standalone`, `ibex-web-core`), beyond the VM/AOT/seam scope the RFC names.
- Every tag proof must be redone, which would also discard 0030.000's proof work.

**Instead.** Fold it into the research doc as a recorded non-goal with a reopen trigger, such as a post-0030.001 profile showing int↔float conversion above some share of interpreter time on real apps.

## 5. Research doc: the gate and the evidence cannot carry five RFCs

**Issue.**
- "241 sites" equals a source `grep -c` (122 in `ibex-vm` plus 119 in `ibex-aot`, including the definition), not a disassembly count.
- The L1I sizes are wrong for the primary target.
- The BTB argument rests on a 2003 result.
- There is no dynamic opcode profile to rank the five ideas.
- Nothing ties the work to the ≤ 1.0× Hermes bar.

**Why fundamental.** Every sub-RFC leans on the land-or-withdraw gate. A +1.5% threshold on "at least one" of six suite-by-tier cells, from 3–5 samples on one Apple Silicon machine, will pass noise. For 0030.000 it also trades trusted base for a speed number alone.

**Instead.**
- Publish an A/A noise floor and require the confidence interval to exclude zero on the pre-declared target suite.
- Add x86-64 Linux and one Cortex-class device.
- Require security-relevant changes to clear a higher bar.
- Lead with the dynamic profile and the Hermes gap.

**0030.002:** no fundamental concerns. The offsets match `dispatch_abi.h`. Expect §2.1 to be null, since an always-hot 832-byte struct stays L1-resident, and §2.2 to be subsumed if 0030.001 lands; per-part measurement handles both.
