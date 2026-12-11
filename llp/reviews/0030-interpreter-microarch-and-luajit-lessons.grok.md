# Panel Review — LLP 0030 Suite (Pass 1, Blind)

- **Seat:** Seat 5 (wt 5) — Grok (`grok -p ... -m grok-4.7 --effort high --disallowed-tools "bash,edit,write"`)
- **Date:** 2026-12-10
- **Targets:** `llp/0030-interpreter-microarch-and-luajit-lessons.research.md`, `llp/0030.000`–`llp/0030.004`
- **Verbatim output:**

---

I'll review LLP 0030 and its five sub-RFCs against the codebase only, and report fundamental issues with a verdict for each document.The documents are in. Next I’ll check the load-bearing claims against the VM, value representation, bytecode, AOT, and formal proofs.**0030 research: REVISE.** **0030.000: REVISE.** **0030.001: READY.** **0030.002: READY.** **0030.003: REVISE.** **0030.004: DROP.**

001 and 002 match the code. `VmState` really is a 64-bit `repr(C)` struct with `aot_depth` at 292 and `cur_module_id` at 296 (`abi.rs`, `dispatch_abi.h`). `OP_GET_BY_ID` and `OP_GET_BY_ID8` both `goto L_get_by_id_body`. `rd_u32` already exists and is `memcpy`. AOT reads `VmState` by field name through `dispatch_abi.h` and checks `IBEX_AOT_ABI_VERSION`. The `preserve_none` + `musttail` kernel is the dispatch shape LLP 0001 already specifies, with computed goto kept as the portable fallback. No fundamental concern on either RFC.

## 0030.000 — Tier B drops the proved NaN net

`f64_to_u64` canonicalizes every NaN to `0x7ff8_0000_0000_0000` before the bits are stored. That is LLP 0001 §3.1, Z3 Theorem 3, and `canonBits` in `formal/aristotle/ibex-aot/AotLoopModel.lean`. It is also what stops tag forgery.

`unpack_sv` does not establish the invariant Tier B assumes. For `STAG_BOXED_DOUBLE` it only rewrites `u >= FIRST_TAG_BITS` (`dispatch_abi.h`). A quiet NaN `0x7ff9_0000_0000_0000` is below that threshold, so it enters a register. `fneg` flips bit 63 and yields `0xfff9_0000_0000_0000`, which is `ETAG_EMPTY`. CBMC proof 6 only asserts `v < FIRST_TAG_BITS`, so this pattern passes today. The store-side `d != d` check is what makes the subsequent `OP_NEG` safe. Tier B removes that check on `NUM_UNOP` / `NUM_BINOP`.

Z3 cannot replace it. `QF_FPBV` does not give `fp.add` / `fp.neg` a hardware NaN payload, so Theorem 6 as written does not prove the ARM default-NaN or Intel QNaN-indefinite claim. `NUM_BINOP` also feeds `fmod` and `inline_prim_to_f64` (which returns a raw C `NAN` for `undefined`) through the same `f64_to_u64`. Those are not closed hardware ops on already-canonical register inputs. Allowing both `0x7ff8…` and `0xfff8…` also makes `0/0` differ between ARM64 and x86-64, which the AOT loop model treats as one canonical pattern.

Land Tier A only: `(double)` of an integer is never NaN, which Theorem 1 already covers. Keep a single canonical NaN on every real `fadd` / `fsub` / `fmul` / `fdiv` / `fneg` store.

## 0030.004 — integers do not belong in the NaN-box

Registers are one `f64` representation: `raw < FIRST_TAG_BITS` means "safe to `u64_to_f64`" everywhere in the C interpreter, AOT emit, Verus, Lean, and Z3. Option 1 breaks that on purpose and puts `ETAG_I32` at `0xfff9_0000_xxxx_xxxx`.

That range is the forgery pattern above. `i32(0)` is today's `ETAG_EMPTY` (`0xfff9_0000_0000_0000`), the hole/TDZ sentinel LLP 0001 identifies by bit equality. `ETAG_UNDEFINED` (`0xfff9_8000_0000_0000`) sits in the same `0xfff9` band. `val < 0xfffa_0000_0000_0000` is therefore not "f64 or i32": it also accepts every leftover pattern in that band, including today's undefined tag if any producer is missed. `ETAG_NULL` and `ETAG_BOOL` already occupy `0xfffa`.

Hot integer code is already AOT's job. `NOT-DOING.md` puts hot compute in AOT or Rust, and `loop_opt_int` / unboxed integer twins plus `AddN` / `IncAndJLessN` already keep those values off the FP unit. A second register encoding makes every safepoint spill and OSR resume (`LLP 0004`: spill `fp->regs`, resume the interpreter at the bytecode PC) accept two bit patterns for the same JS number.

Do not spike this. If a profile still shows integer traffic in the interpreter, extend the existing unboxed AOT twins or the existing numeric opcodes.

## 0030.003 — Track A rewrites code the verifier did not check

Own-inline `GetById` is already a shape check plus `kind == PIC_OWN_INLINE` (`L_get_by_id_body`). LLP 0023 already turns monomorphic sites into AOT `MonoOwnInline` offline via `--pgo-feedback` / `--aot-feedback`, with a cold fallback that still checks the live PIC. The PIC side table is the specialization. Cloning the function and rewriting byte 0 to `0xC0..0xDF` does not remove a check the handler cannot already inline (that part is 0030.002).

It also leaves the executed bytes outside the proof that justifies eliding bounds checks. LLP 0002's verifier theorem applies to bytes `verify_function` accepted. Quickened opcodes are defined to be rejected on the wire. `RULES.md` forbids generating at runtime what can be built ahead of time; this specialization already is.

Drop Track A. Keep Track B only as a compiler peephole after the dynamic bigram measurement, and only for pairs that clear that bar.
