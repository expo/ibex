# Panel Review — LLP 0030 Suite (Pass 2, Blind)

- **Seat:** Seat 2 (wt 2) — Fable (`claude -p --model fable --effort xhigh`)
- **Date:** 2026-12-10
- **Targets:** Revised `llp/0030-interpreter-microarch-and-luajit-lessons.research.md`, `llp/0030.000`–`llp/0030.004`
- **Verbatim output:**

---

**Verdict: no fundamental issues remain; all five active documents are ready to start empirical prototyping.** Two conditions must be fixed before anything lands. I verified against source only: no compiler, disassembly or benchmark runs were possible in this session, so every instruction-count, spill and Clang-version claim in the suite is unchecked by me.

| Doc | Verdict | Basis in the code |
|---|---|---|
| 0030 research | READY | Working set is 11 of 15; no NOT-DOING conflict; execution order and A/A gate are coherent. |
| 0030.000 NaN canon | READY | `num_opt.rs:343-348` and `:371-373` do re-canonicalize every known-numeric op, so the premise holds. Step 2 keeps `f64_to_u64` at every box, so it is sound. |
| 0030.001 dispatch | READY (Phase A and the Phase B prototype) | The `&budget` sites at `dispatch.c:1294, 1373, 1384, 1422` exist as described. Condition 2 applies before deleting CGOTO. |
| 0030.002 layout/decode | READY | Offsets 152, 296 and 328 are correct. Both proposed hot groups sum to exactly 64 bytes. ABI version is 4 at all three cited sites. |
| 0030.003 PIC/superinstructions | READY to prototype | `slot` is `u32` and `icap` is 16 bits, so the bit-31 sentinel is sound. Condition 1 applies before landing. |
| 0030.004 | DROP confirmed | The tag-band collision claim matches `dispatch_abi.h:22-23`. |

## Conditions before landing

1. **0030.003 Track A is an AOT ABI change and the RFC omits the bump.**
   - AOT-emitted C reads `PicEntry.slot` and `kind_epoch` directly in `emit_ic.rs`, `fast_leaf.rs`, `loop_opt_call.rs` and `direct_call_emit.rs`.
   - A stale artifact would index `holder + 16 + slot*4` with bit 31 set, which is an out-of-bounds cage read.
   - Fix: bump `IBEX_AOT_ABI_VERSION`, as 0030.002 already does.
   - `MegaGetEntry` copies `slot` verbatim (`pic_cache.rs:113, 822`), so mega readers need the mask too.
   - The `sl >= icap` fallback must keep the `PIC_OWN_INLINE` overflow read at `dispatch_abi.h:1162`. An entry keyed by shape can legitimately hit an object with a smaller `icap`, so that branch is not only "other kinds".

2. **0030.001 "delete CGOTO if Phase B wins" is decided on arm64 macOS only.**
   - `preserve_none` needs Clang 19+. Five of the six CI jobs are `ubuntu-latest`, where I believe the default Clang is 18 (not checked from here).
   - After deletion, Linux, GCC and older-Clang builds would silently fall to the portable switch. The tail-call engine would then be tested only by the single macOS job.
   - The gate only compile-checks x86-64, while the research question names Linux as a target.
   - Fix: add an x86-64 A/B and a toolchain floor to the gate, or keep CGOTO as the fallback.

## Smaller corrections (non-blocking)

- **0030.001 escape count:** `ibex_dispatch_call_aot` is `IBEX_ALWAYS_INLINE` (`dispatch_abi.h:709`) and only dereferences `budget_io`. So `:1422` is not a cross-TU escape; three sites are real. Patching it anyway is harmless.
- **0030.001 Phase B shrink-wrapping:** step 4 relies on Clang shrink-wrapping cold spills. In the LLVM versions I know, that pass places one save/restore region per function, so handlers with two or more cold call sites would keep an fp/lr prologue on the hot path. Tail-calling into cold continuation handlers avoids this; the §3.1 disassembly audit will show it either way.
- **0030.000 Step 2:** `loop_opt_emit.rs` already has unboxed `_d{r}` locals via `emit_unboxed_body`. Extend that rather than adding a parallel `_f{r}` mechanism.
- **0030.000 Step 3:** `snapshot_validate.rs:473` only rejects `>= FIRST_TAG_BITS`, so that validator is the cold place to tighten. Step 3 does not list it.
