# Panel Review — LLP 0030 Suite (Pass 2, Blind)

- **Seat:** Seat 3 (wt 3) — Astra (`codex exec -s read-only -m gpt-6-astra -c model_reasoning_effort="max"`)
- **Date:** 2026-12-10
- **Targets:** Revised `llp/0030-interpreter-microarch-and-luajit-lessons.research.md`, `llp/0030.000`–`llp/0030.004`
- **Verbatim output:**

---

`READY` means ready for empirical prototyping.

| Document | Verdict |
|---|---|
| 0030 research | READY |
| 0030.000 NaN canonicalization | READY |
| 0030.001 dispatch | READY |
| 0030.002 layout/decode | READY |
| 0030.003 PIC encoding/superinstructions | REVISE |
| 0030.004 tagged integers | DROP — retain withdrawal |

One remaining fundamental issue:

**0030.003 changes the shared native AOT/runtime ABI without requiring its own ABI-version bump.** Existing generated AOT code embeds raw `PicEntry.slot` addressing ([emit_ic.rs:304](/tmp/ibex3-wt-llp0030/crates/ibex-aot/src/emit_ic.rs:304)). Registration checks the ABI version and bytecode hash, which would still match after a PIC-only encoding change ([aot_rt.rs:33](/tmp/ibex3-wt-llp0030/crates/ibex-vm/src/aot_rt.rs:33)). Previously compiled modules could therefore interpret encoded slots as ordinary indices, producing invalid memory accesses. Updating current readers does not invalidate those artifacts.

Require an ABI-version increment with the PIC encoding change, independently of whether 0030.002’s optional layout change lands, and verify rejection of artifacts using the previous encoding.