# Panel Review — LLP 0030 Suite (Pass 2, Blind)

- **Seat:** Seat 4 (wt 4) — Opus (`claude -p --model opus --effort xhigh`)
- **Date:** 2026-12-10
- **Targets:** Revised `llp/0030-interpreter-microarch-and-luajit-lessons.research.md`, `llp/0030.000`–`llp/0030.004`
- **Verbatim output:**

---

# LLP 0030 Pass 2 review

Four documents are ready for empirical prototyping and 0030.004 stays dropped. 0030.001 and 0030.003 still have one fundamental problem each.

## Verdicts

| Doc | Verdict | Basis |
|---|---|---|
| **0030** research | **READY** | The order, the A/A noise floor and the land gate are sound. §2.5 repeats the false history in issue 1 and needs the same correction. |
| **0030.000** NaN | **READY** | The premise holds. `emit_add_op` and `emit_num_binop` (`num_opt.rs:346,372`) canonicalize after every proven-numeric op. The single canonical NaN survives because only boxed values are ever observed. The ingress sites cited exist and only check `>= FIRST_TAG_BITS` (`dispatch_abi.h:613`, `vm.rs:1129`, `serde_fast.rs:453`). Not fundamental: `loop_opt*` already keeps unboxed `_d{r}` doubles and boxes them only at loop exits (`loop_opt_emit.rs:291,417`). Step 2 should extend that code rather than add a second `_f{r}` mechanism. |
| **0030.001** dispatch | **REVISE** | Phase A can start now: all 4 `&budget` sites are at `dispatch.c:1294,1373,1384,1422`, and the `&cage` uses in `pack_sv` exist. Phase B has issues 1 and 2. |
| **0030.002** layout/decode | **READY** | Verified: `VmState` offsets (`gc_stress`@152, `cur_module_id`@296), ABI version `4` at `abi.rs:260`, `dispatch_abi.h:134` and `ibex-aot/src/lib.rs:56`, and the `OP_MOV` fix. §2.1 and §2.3 will likely measure null, but each part is gated on its own A/B. |
| **0030.003** PIC/superinstructions | **REVISE** | Track B, gated on the dynamic profile, is fine. Track A's encoding has issue 3. |
| **0030.004** `ETAG_I32` | **DROP** | Withdrawing it is correct, and the reopen trigger is concrete. |

## Remaining fundamental issues

**1. 0030.001 says `preserve_none` is the new ingredient, but Phase 0 already used it.**
- **What the RFC claims (and research §2.5):** Phase 0 tried `musttail` "under the standard C ABI", and "Clang 19+ added `preserve_none`" is what changed since.
- **What git shows:**
  - The original prototype `081e856` already had `#if __has_attribute(preserve_none)` → `IBEX_CC __attribute__((preserve_none))` on every handler, with `musttail` dispatch.
  - It was replaced by computed goto in `1311181` on the same day (Dec 2), about 36 minutes later.
  - LLP 0001:19 also describes the design as `musttail` + `preserve_none`.
- **Caveat:** I couldn't run clang here (it needed approval), so I didn't confirm the attribute was active on that day's toolchain. The RFC's own "Clang 21" claim and the date strongly suggest it was.
- **What actually changed:** the kernel grew to about 26K instructions, and the `&budget` escape now exists. That is all.
- **Also:** the "1,214 remaining stack accesses" figure is for the whole function, which is mostly cold paths.
- **Fix:**
  - Correct the history and recover why `081e856` lost.
  - Make Phase B's entry condition a hot-handler spill audit after Phase A. Today that audit (§3) only runs after Phase B is built.
  - Example: `vm` sits in a stack slot at `[sp,#0xb0]` but is read on the hot path by `TRY_CALL_CLOSURE` (`vm->funcs`, `vm->frames_end`). If no such hot-handler stack traffic is left after Phase A, skip the most expensive rewrite in the suite.

**2. Phase B's A/B gives tail calls credit for a change computed goto can make too.**
- Phase B includes 0030.002 §2.2 (de-aliasing the narrow `*8` fast paths) and is measured against Phase A, which doesn't have it.
- §2.2 can be built under computed goto, yet a Phase B win leads to deleting the computed-goto path.
- This is the same confound Phase A was created to remove for `&budget`.
- **Fix:** use "Phase A + §2.2 under computed goto" as the baseline, then compare Phase B against that.

**3. 0030.003 Track A: putting a bit-31 sentinel in `PicEntry.slot` risks out-of-cage reads.**
- `slot` is read raw at about 88 C-side sites in 16 files. Many of them are AOT-emitted C inside Rust format strings, which nothing type-checks.
- `record_mega_get_key_impl` copies `e.slot` straight into `MegaGetEntry` (`pic_cache.rs:113`).
- `emit_ic.rs:304` emits `cage + aux_u32 + 16 + (size_t)entries[0].slot * 4u` for `PIC_PROTO_INLINE` with no bounds check. Because the multiply is in `size_t`, it doesn't wrap: one missed decode reads about 8 GiB past the holder.
- The RFC's audit list names 6 files. It misses `fast_leaf.rs` (12 reads), `loop_opt_emit.rs`, `loop_opt_call.rs`, `direct_call_emit.rs`, `emit.rs`, `dispatch_fast_inline.h`, and the `mega_get`/`mega_put` copies. Its "zero hazards" claim is therefore wrong.
- **Fix:** rename the field (for example `slot_enc`) in both `abi.rs` and `dispatch_abi.h`, and read it only through an accessor. Then any unconverted reader, including AOT output, fails to compile.
- Not fundamental, but worth knowing: the `kind_epoch` check it removes reads the cache line already loaded for `shape_id` and runs in parallel with the slot load. Expect it to land below the +1.5% bar.

Once these are fixed, the suite can start empirical prototyping. Phase A of 0030.001, the ceiling probe for 0030.000, and the Step 0 dynamic profiler can start immediately.
