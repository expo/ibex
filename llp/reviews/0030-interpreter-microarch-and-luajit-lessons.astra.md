# Panel Review — LLP 0030 Suite (Pass 1, Blind)

- **Seat:** Seat 3 (wt 3) — Astra (`codex exec -s read-only -m gpt-6-astra -c model_reasoning_effort="max"`)
- **Date:** 2026-12-10
- **Targets:** `llp/0030-interpreter-microarch-and-luajit-lessons.research.md`, `llp/0030.000`–`llp/0030.004`
- **Verbatim output:**

---

| Document | Verdict | Assessment |
|---|---|---|
| **0030 research** | **REVISE** | Keep the portfolio; revise its safety and proof claims below. |
| **0030.000** | **REVISE** | Integer-conversion tier is sound; arithmetic tier needs a complete invariant and proof boundary. |
| **0030.001** | **READY** | No fundamental concerns with the gated dispatch experiment. |
| **0030.002** | **READY** | No fundamental concerns with the independently measured layout and decode changes. |
| **0030.003** | **REVISE** | Track A needs a sound specialization/invalidation protocol. No fundamental concerns with Track B. |
| **0030.004** | **READY** | No fundamental concerns with the explicitly gated feasibility spike. |

Three fundamental issues, most serious first:

1. **0030.000 — The proposed changes do not establish the NaN invariant required by unchecked arithmetic.**  
   The RFC tightens C’s `unpack_sv`, but Rust’s [unpack_small_value](/tmp/ibex3-wt-llp0030/crates/ibex-vm/src/vm.rs:1123) independently admits payloaded NaNs below `FIRST_TAG_BITS`. Those values reach interpreter registers through Rust property slow paths. [Snapshot validation](/tmp/ibex3-wt-llp0030/crates/ibex-vm/src/snapshot_validate.rs:472) also accepts them. Consequently, fixing the C reader alone leaves the arithmetic tier’s central precondition false. Under T1b, an invariant about attacker-writable `BoxedDoubleCell` contents cannot substitute for validation when reading them.

   **Instead:** Define the invariant on trusted values after every numeric ingress, enforce it in both Rust and C, and strengthen the boundary proofs accordingly. Keep Tier B disabled until that invariant is closed across all producers; Tier A can proceed independently.

2. **0030.003 — A quickened opcode is not tied to the cache state that justified its specialization.**  
   The proposed own-inline handler checks the receiver against the **current mutable** `entries[0].shape_id`, then assumes its kind remains `PIC_OWN_INLINE`. But [insert_pic](/tmp/ibex3-wt-llp0030/crates/ibex-vm/src/pic_cache.rs:1108) replaces entries, [invalidate_all_pics](/tmp/ibex3-wt-llp0030/crates/ibex-vm/src/lockdown.rs:390) clears them, and [AOT execution shares the same PIC table](/tmp/ibex3-wt-llp0030/crates/ibex-aot/src/emit.rs:249). Matching a repopulated entry’s shape does not establish the kind assumed by the rewritten opcode. The proposed “checks ONLY” list also removes the existing [empty-slot rejection](/tmp/ibex3-wt-llp0030/crates/ibex-vm/src/dispatch_abi.h:1149), which shape equality does not replace.

   **Instead:** Retain the kind and empty-slot guards initially. Removing the kind guard requires a stable specialization record or a version/invalidation protocol covering every PIC writer, including AOT and reset paths. Benchmark that complete design; unchanged instruction lengths alone do not establish equivalence.

3. **0030.000 — The proposed Z3 theorem does not prove the hardware NaN-payload claim as stated.**  
   SMT floating-point NaNs do not preserve the sign/payload identity needed for this argument; converting an arithmetic NaN back to bits does not establish the proposed two-pattern restriction. The [existing proof](/tmp/ibex3-wt-llp0030/formal/z3/ieee754_value.smt2:20) avoids that problem by explicitly replacing every NaN with canonical bits. Assuming that arithmetic produces one of the two desired encodings would make the new theorem conditional on the very hardware behavior being justified.

   **Instead:** Separate the portable non-NaN conversion proof from a bit-vector model of target-specific NaN propagation. State the ISA, compiler, and floating-point-mode assumptions explicitly in the trusted boundary, and update affected models rather than presenting generic `fp.add`/`fp.neg` reasoning as a payload-level proof.

Read-only review against `0f23c69`. The reported disassembly and benchmark totals were not independently reproduced.