# Panel Review — LLP 0030 Suite (Pass 2, Blind)

- **Seat:** Seat 1 (wt 1) — Neon (`google/gemini-4-neon`, read-only blind research subagent)
- **Date:** 2026-12-10
- **Targets:** Revised `llp/0030-interpreter-microarch-and-luajit-lessons.research.md`, `llp/0030.000`–`llp/0030.004`
- **Verbatim output:**

---

# Seat 1 (Neon) — Pass 2 Blind Review: Revised LLP 0030 Suite

Reviewed all six revised documents in `/tmp/ibex3-wt-llp0030` directly against the codebase (`abi.rs`, `dispatch*.c`, `dispatch_abi.h`, `build.rs`, `num_opt.rs`, `emit.rs`, `emit_ic.rs`, `pic_cache*.rs`, `object*.rs`, `spec.rs`, `snapshot_validate.rs`, `formal/`), plus `./ref-check`, `node scripts/caps.mjs`, and Clang 21 codegen checks for `arm64-apple-darwin` and `x86_64-linux-gnu`.

## Verdicts

| Document | Verdict | Summary |
|---|---|---|
| **0030 research** | **READY** | Dependency order, A/A noise gate, Phase 0 history, and withdrawal record are sound. |
| **0030.000** (NaN canon / AOT unboxed chains) | **READY** | Ceiling-first probe + single-canonical-NaN AOT unboxed `double` chains + `BoxedDouble` ingress tightening resolve all Pass 1 soundness/proof issues. |
| **0030.001** (`&budget` fix + `preserve_none`/`musttail`) | **READY** | Isolating the 4 `&budget` escapes as Phase A before Phase B `preserve_none`+`musttail`, deleting CGOTO if Phase B wins, and verifying `arm64` + `x86_64` + PGO are all sound. |
| **0030.002** (`VmState` packing / narrow de-alias / `rd_u32`) | **READY** | `OP_MOV` fixed, `IBEX_AOT_ABI_VERSION` bump to `5` specified, §2.2 cleanly decoupled from `0030.001`, and §2.1/§2.2/§2.3 independently gated. |
| **0030.003** (zero-SMC PIC + profiled superinstructions) | **REVISE** | Track B is ready; Track A (`slot < icap` encoding) has a real soundness hazard on `PicEntry` zero-initialization / `shape_id == 0` and an incomplete writer/reader boundary (Issue #1 below). |
| **0030.004** (dual-number `ETAG_I32`) | **DROP** | Correctly withdrawn with clear institutional memory and empirical reopen trigger. |

---

## Remaining Fundamental Issues (1)

### 1. `0030.003` Track A (`slot < icap` sentinel encoding): `Pic4::default()` / `shape_id == 0` soundness bug + shared `PicEntry` boundary
In `0030.003` §1 (Track A), the proposal replaces the `kind == PIC_OWN_INLINE` check with checking only `sl < icap` after matching `e->shape_id == sh`, relying on non-`PIC_OWN_INLINE` entries having bit 31 set in `e->slot` (`>= 0x8000_0000`, so `>= icap`). There are two concrete soundness flaws with this as written against the actual codebase:

1. **Empty `PicEntry` (`Pic4::default()` / `PIC_EMPTY`) has `shape_id == 0` AND `slot == 0`:**
   - Every `Pic4` is zero-initialized (`Pic4::default()` in `modules_rt.rs:455,486`, `realm_template_reset.rs:240,287`, `lockdown.rs:393`, `dispatch_shared.inc.c:55,107`).
   - Crucially, **`L_get_by_id_body` (`dispatch_shared.inc.c:345`), `L_put_by_id_body` (`:483`), `L_get_global_by_id_body` (`:30`), `L_put_global_by_id_body` (`:69`), and `inline_pic_get_own_props` (`dispatch_abi.h:1183`) do NOT check `sh != 0u` before matching `e->shape_id == sh`!** (Only some AOT probes in `emit_ic.rs:319,361,536` check `_sh != 0u`, and `emit_ic.rs:287,292` PGO probes do not.)
   - Today, if an attacker under **T1b** (in-cage write) corrupts an `ObjectCell`'s `header.extra` (`shape_id`) to `0` (or if any uninitialized/zero-shape object reaches a freshly zeroed `Pic4`), `e->shape_id == sh` matches `0 == 0`, and the existing `kind == PIC_OWN_INLINE` (`0 == 1`) **is the sole check that rejects the empty entry!**
   - Under Track A, an empty `PicEntry` has `slot == 0 < icap`, so removing `kind == PIC_OWN_INLINE` causes a zeroed `PicEntry` to **hit as `PIC_OWN_INLINE` slot 0** on any `shape_id == 0` object — turning `Pic4::default()` into a live slot-0 read/write (and on `PutById`, allowing writes to slot 0 of a frozen/corrupted object without hitting the slow path).
   - **Fix required in spec if Track A is kept:** Either (a) require `sh != 0u` (or make `Pic4::default()` initialize `slot = 0x8000_0000u` — note that breaks all-zero demand-paging / `Default` expectations if `Pic4` relies on zeroed allocation), **or** (b) invert the encoding so `PIC_OWN_INLINE` stores `slot` as `sl` only with an explicit non-zero shape guard AND ensure `dispatch_shared.inc.c:55,107` (`spic->entries[0].shape_id = 0`) also sets `slot = 0x8000_0000u` (or checks `sh != 0u` at every probe). Notice that adding `sh != 0u` to the hot path gives back part of the ~1-2 instructions Track A is trying to save!

2. **Incomplete writer/reader audit scope (`PicEntry` -> `MegaGetEntry` / `ByValEntry` / AOT `emit_ic.rs`):**
   - `0030.003` §2 lists `pic_cache.rs`, `object.rs`, `fast_paths_w18.rs`, `dispatch*.c`, `dispatch_abi.h`, `emit_ic.rs`, but `PicEntry` is also constructed/read raw in **`object_put.rs`, `fast_paths.rs`, `subsystems.rs`, `es2024_wave2.rs`, `typed_array_es2024.rs`, `pic_cache_byval.rs`, `dispatch_coll.c:1123`, `direct_call_emit.rs:564`, `fast_leaf.rs:688,853`, `loop_opt_call.rs:968,1004`, `loop_opt_emit.rs:348-360`**, and `PicEntry.slot` is copied verbatim into `MegaGetEntry.slot` (`pic_cache.rs:113,822`, `fast_paths.rs:38`).
   - If bit 31 is set in `PicEntry.slot` for non-`PIC_OWN_INLINE`, every `MegaGetEntry` / `ByValEntry` / AOT slow-path consumer that reads `.slot` without masking `& 0x7fff_ffffu` (e.g., `PIC_OWN_OVERFLOW` doing `aux_u32 + sl`, `PIC_PROTO_INLINE` doing `holder + 16 + sl * 4u`, `pic_cache_byval.rs:276` checking `e.slot <= 0x00ff_ffff`) will silently break or OOB-read the cage unless `PicEntry` hides raw `.slot` behind constructors/accessors or strips bit 31 at every non-inline boundary.
   - Furthermore, note `L_get_by_id_body` (`dispatch_shared.inc.c:368`) calls `inline_read_own_slot`, which handles `slot >= icap` by falling into overflow lookup! So Track A also requires replacing the `inline_read_own_slot` call on the fast path with a direct inline-only `sl < icap` read (keeping the `sv == SV_EMPTY` check), rather than passing the tagged `sl` into `inline_read_own_slot`.

### Minor Non-Blocking Note (for implementation hygiene, not a blocker)
- In `0030.000` Step 3, `crates/ibex-vm/src/snapshot_validate.rs:473` currently also checks `bits >= FIRST_TAG_BITS` on `BoxedDoubleCell` (and doesn't check `DoubleArrayCell` elements at `:501` because `DoubleArray` reads pass through `f64_to_u64`, though `loop_opt_typed.rs:275,800` loads raw `double` into unboxed `_d{dst}` and re-canonicalizes on exit via `f64_to_u64`). Worth checking `snapshot_validate.rs:473` alongside `unpack_sv` / `unpack_small_value` / `unpack_sv_fast` when implementing Step 3 so all `BoxedDouble` ingress sites enforce identical NaN canonicalization.

---

## Overall Recommendation
`0030`, `0030.000`, `0030.001`, `0030.002`, and `0030.004` (withdrawn) are **ready to proceed to empirical prototyping**. Only `0030.003` Track A needs a brief revision to fix the `Pic4::default()` / `shape_id == 0` empty-entry soundness hole and require a central `PicEntry` helper / full writer-reader audit (or drop Track A if adding the `sh != 0u` guard erases the micro-win).
