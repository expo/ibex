# Panel Review — LLP 0028 Suite (Pass 1, Blind)

- **Seat:** Seat 1 (wt 1) — Neon (`google/gemini-4-neon`, read-only blind research subagent)
- **Date:** 2026-12-10
- **Targets:** `llp/0028-tigerstyle-hardening.research.md`, `llp/0028.000`–`llp/0028.003`
- **Verbatim output:**

---

# Seat 1 (Neon) Blind Panel Review — LLP 0028 TigerStyle Hardening Suite

Audited directly against `06a87f6` (and current `HEAD` `748be3f`), `rules/RULES.md`, `rules/NOT-DOING.md`, `TCB.md`, and the referenced production C/Rust sources.

---

## Verdicts Summary

| Document | Verdict | Rationale |
|---|---|---|
| **LLP 0028** (`0028-tigerstyle-hardening.research.md`) | **REVISE** | Good overall diagnosis (right to reject a blanket/Zig rewrite and keep `ibex_dispatch_enter` monolithic), but its working-set / baseline claims are stale vs `HEAD`, and it bundles two high-ROI bug-fixing tracks (`0028.001`, `0028.002`) with a high-churn C refactor (`0028.000`) and a flawed state-machine/snapshot spec (`0028.003`). |
| **LLP 0028.000** (`0028.000-tigerstyle-c-fastpath-kernel.rfc.md`) | **REVISE** | `IBEX_ASSERT` + `ibex_builtins_gen.h` + `OFF_*` parity + warning tightening are solid, **but** four load-bearing assumptions fail against HEAD: (1) `dispatch_abi.h` is already 1,416/1,500 lines and `dispatch_fast_inline.h` is 1,473/1,500 lines (`caps.mjs` breaks if you add dozens of `OFF_*` macros + `IBEX_ASSERT` there); (2) CBMC does **not** define `CBMC` unless passed `-DCBMC` (it defines `__CPROVER__`) and `verify-cbmc.sh` passes neither; (3) the "unbounded hash-probe `while` loops" claim in `dispatch_fast_w18.c` is factually wrong for `T1b` (the tables are freshly allocated local/nursery tables with load factor < 0.75); (4) splitting `dispatch_native.c`/`dispatch_coll.c` into ~70-line helpers hits the 1,500-line file cap (both are 1,428 lines) and risks release codegen churn for low security ROI. |
| **LLP 0028.001** (`0028.001-tigerstyle-moving-gc.rfc.md`) | **REVISE** | Highest-leverage RFC in the suite, **but** has two fundamental flaws against `gc.rs`: (1) the proposed `verify_post_gc_invariants` assertion that `external_bytes == sum of live owned externals` and "zero `FLAG_REMEMBERED`/nursery pointers" **breaks on minor GC** (minor GC does *not* sweep dead old-gen cells or old-gen externals, and skips old-gen `WeakMap` cells unless remembered — only newly evacuated/remembered old-gen cells are walked); (2) the proposed `max_passes = total_weak_entries + 2` ephemeron bound and `charge_aux` mid-GC scratch reservation conflict with `collect_minor`'s OOM escalation and `WeakMap`s discovered late during Cheney scanning. |
| **LLP 0028.002** (`0028.002-tigerstyle-vm-rooting-and-scratch.rfc.md`) | **REVISE** | Real, confirmed P1 bug class (`descriptor.rs:31,47,54,321,340,414,418,433` and `array.rs:153,269,366,387` genuinely leak GC roots on `?`), **but** the RFC misses two load-bearing facts on HEAD: (1) `slow.rs` is only 33 of 59 `extern "C"` slow-path entry points (the rest are in `slow_calls.rs`, `compact_slow.rs`, `aot_rt.rs`, `fast_paths_w21.rs`, `modules_rt.rs`), and `dispatch_native` lives in `host.rs:1252` (not `vm.rs`); (2) replacing `vm_exec.rs:53`'s `Vec<Value>` with `VmScratch` ignores the far larger leak: `RootScope::slice_to_vec` (`root.rs:334`) allocates an **unbudgeted `Vec<Value>`** on 10 call sites across `slow_calls.rs`, `proxy.rs`, `typed_array_es2024.rs`, `promise_es2024.rs` — and `RootScope::root` itself (`root.rs:250-265`) calls `handles.push` *unconditionally* after `precheck_aux_growth` (which only latches OOM without returning `Err`). |
| **LLP 0028.003** (`0028.003-tigerstyle-snapshots-and-agent-state-machine.rfc.md`) | **REVISE** (or **DROP** §2.2) | §2.1 (`SnapshotDecodeBudget` in `snapshot_restore.rs`) addresses a real pre-validation memory-amplification gap, **but** §2.2 contains **two load-bearing invariants that are factually false on HEAD** and an anti-pattern under `panic = "abort"`: (1) `actual_spent + refund == reserved_fuel` is **violated whenever nested overdraw fuel fires** (`TaskBudget::settle_fuel_reservation` in `tools/mod.rs:339-341` explicitly handles `actual_spent > reserved`!); (2) `lock_unpoisoned` (`unwrap_or_else(|e| e.into_inner())`) silently continues operating on **corrupted shared state** after a panic in debug/test or non-abort builds, and under release `panic = "abort"` mutex poisoning is **unreachable anyway** — so replacing 18 `.lock().unwrap()` calls in 3 of 159 agent lock sites adds churn for zero release safety gain. |

---

## Top 5 Fundamental Issues Across the Suite (Most Serious First)

### 1. [LLP 0028.001] `verify_post_gc_invariants` asserts major-GC-only invariants after *minor* GC — guaranteed false positives on valid heaps
- **Evidence:**
  - `0028.001` §2.3 (lines 65–70) specifies `verify_post_gc_invariants(&self, is_major: bool)` walking `[8, template_ptr)` and `[active_old_start, old_ptr)` to assert:
    - *"every pointer field ... points strictly inside `[8, template_ptr) ∪ [active_old_start, old_ptr)`"*
    - *"Recomputes the exact sum of live owned `self.externals` bytes and asserts `sum == self.external_bytes`"*
    - *"Asserts every live `StringExternal`/`ArrayBuffer`/`BigInt` cell's `ept_handle` resolves to a live matching-kind EPT slot."*
  - In actual `HEAD` (`crates/ibex-heap/src/gc.rs:594-775`):
    - **Dead old-gen cells remain in `[active_old_start, old_ptr)` after minor GC** until the next major GC compacts them! A dead old-gen cell is never scanned during minor GC, so:
      1. If an unreachable old-gen cell was written with a nursery pointer *or* points to a dead old-gen `StringExternal`/`ArrayBuffer` whose payload was detached/freed or whose old-gen neighbor is dead, walking every cell linearly in `[active_old_start, old_ptr)` visits **unreachable garbage cells**.
      2. Even worse: if an old-gen `StringExternal` / `ArrayBuffer` was allocated in old gen and then became unreachable (not young, so not in `young_externals`), its `externals[id]` slot stays `live = true` until `collect_major` sweeps it (`gc.rs:1036-1060`). Meanwhile, a detached `ArrayBuffer` (`ept_handle == 0`) or `HostArena` cell left behind in unreachable old-gen garbage has no live EPT slot.
      3. Worse still: **look at `gc.rs:622-644` + `gc_telemetry.rs:152-167`**: `scan_cell_pointers` explicitly **skips** `FLAG_WEAK_ENTRIES` `SmallValueArray`s (`gc_telemetry.rs:153-155`). And an old-gen `WeakMap` that was *not* in `self.remembered` (because its key was written into `entries` with a write barrier on `entries` — or wait: in `dispatch_fast_extra.c:175-178`, `WeakMap.set` remembers `col_off`, so if an unreachable old-gen `WeakMap` or `SmallValueArray` exists, linear old-gen scanning still visits dead cells).
      4. Also, `gc.rs:740-756` only sweeps `young_externals`; `self.external_bytes` still includes all dead *old-gen* `externals` slots, AND `external.rs:289-307` does **not** track shared-atomic (`#[cfg(feature = "shared-memory")]`) or detached/resized buffers identically to a cell walk (multiple cells cannot share one `ext_id`, EXCEPT `gc.rs:1036-1052` sums over `self.externals`, NOT over cells — if a dead old-gen cell had `alloc_external` called before OOM before linking into a cell, `self.externals` has a live unreferenced entry until major GC!).
  - Additionally, `gc.rs:599-601` and `731-735` escalate minor GC directly into `collect_major_inner`, and `gc_snapshot.rs:153-155` calls `self.alloc_external(...)` *inside* `evacuate_cell` (allocating a `Vec`/`Box` on the Rust heap during GC for `>16 KiB` `HostArena` strings!). `0028.001` §2.1 completely misses `gc_snapshot.rs:154` (`slice.to_vec().into_boxed_slice()`), `gc.rs:741` (`core::mem::take(&mut self.young_externals)`), and `gc.rs:1065` (`self.external_free.push`).
- **Why this is fundamental:** Writing a post-minor linear old-gen verifier that assumes every cell in `[active_old_start, old_ptr)` is live and every `externals` entry matches live cells will either fail immediately on valid programs (dead old-gen cells holding stale pointers/detached EPT handles, or `externals` slots awaiting major sweep) or force you to weaken the checker until it checks almost nothing.
- **What to do instead:**
  1. Split post-GC verification cleanly by generation:
     - **Post-major (`is_major == true`):** Every cell in `[8, template_ptr) ∪ [to_start, old_ptr)` IS provably live (Cheney compacted). Here linear scanning for zero nursery/from-space pointers, zero `FLAG_FORWARDED`/`FLAG_REMEMBERED`, EPT handle resolution (allowing `ept_handle == 0` for detached `ArrayBuffer`/inline `BigInt`), and `sum(self.externals live bytes) == self.external_bytes` is 100% sound.
     - **Post-minor (`is_major == false`):** Walk **from roots** (or assert `nursery_ptr == nursery_start`, `remembered.is_empty()`, `!remembered_overflow`, and verify every cell in `[scan_start, old_ptr)` — the newly promoted region — plus every reachable object via a read-only root-graph walk has zero nursery pointers and zero `FLAG_FORWARDED`/`FLAG_REMEMBERED`). For `external_bytes`, check against `self.externals` table invariants (not cell walk) after minor GC.
  2. Fix the **actual** mid-GC allocation sites together: swap `self.remembered` AND `self.young_externals` with reusable scratch `Vec`s (`gc.rs:623,741`), reuse `gc_weak_cells`/`gc_weak_refs` with `try_reserve` (no `charge_aux` during GC that could spuriously trigger OOM when `max_heap_bytes` is already full — see Issue 5 below), and document `gc_snapshot.rs:154` as an intentional `HostArena` copy-on-promotion boundary.

---

### 2. [LLP 0028.003] Fuel conservation assertion is false under nested overdraw, and `lock_unpoisoned` is an anti-pattern under `panic = "abort"`
- **Evidence:**
  - `0028.003` §2.2.3 (line 58): *"Assert fuel conservation on turn exit: `refund <= reserved_fuel` and `actual_spent + refund == reserved_fuel` (when finite `reserved_fuel` was granted)"*.
  - Actual `HEAD` (`crates/ibex-agent/src/tools/mod.rs:327-342` and `crates/ibex-vm/src/fuel.rs:246-260`):
    ```rust
    pub fn settle_fuel_reservation(&self, reserved: u64, actual_spent: u64) {
        if self.max_total_fuel == u64::MAX {
            self.add_fuel(actual_spent);
            return;
        }
        if actual_spent < reserved {
            let refund = reserved - actual_spent;
            ...
        } else if actual_spent > reserved {
            self.add_fuel(actual_spent - reserved);
        }
    }
    ```
    When a synchronous Rust reentrant frame (`Array.prototype.sort`, getter, `JSON.stringify` replacer, Proxy trap) runs out of fuel mid-callback, `Vm::take_overdraw_slice()` (`fuel.rs:246`, default cap `DEFAULT_NESTED_OVERDRAW_CAP = 65_536` in `vm.rs:35`) deliberately grants bounded overdraw fuel so the unwind completes cleanly. Therefore **`actual_spent` legitimately exceeds `reserved_fuel`** (by up to `nested_overdraw_cap` + slice rounding)! Asserting `actual_spent + refund == reserved_fuel` (or `fuel_spent <= reserved_fuel`, line 27) will **abort the host process in production** on an adversarial guest script that triggers nested overdraw — a direct `T1b` / `panic = "abort"` violation!
  - `0028.003` §1.2.1 & §2.2.2 (lines 24, 53-54): claims *"Under `panic = "abort"` (release), any poisoned mutex ... crashes the host process"* and proposes `lock_unpoisoned` (`m.lock().unwrap_or_else(|e| e.into_inner())` with `debug_assert!`).
    - **Under `panic = "abort"` (`Cargo.toml:39`), a mutex can NEVER become poisoned** — poisoning only happens during stack unwinding (`panic = "unwind"`), because `abort` terminates the process immediately at the panic site before any `MutexGuard::drop` runs!
    - Under `cargo test` (`panic = "unwind"`), silently calling `e.into_inner()` *after* a `debug_assert!` doesn't avoid aborting in debug (the `debug_assert!` panics anyway), and in any hypothetical unwind-enabled release embedding, calling `.into_inner()` on a poisoned `tool_state` or `artifact_store` mutex **breaks TigerStyle safety** by continuing to run on half-mutated security state (e.g., partial `allowed_tools` / `effect_ledger` / `WireArtifactTable` updates)!
    - Worse, `crates/ibex-agent/src/` has **159** `.lock().unwrap()` calls across the crate (`exec.rs` + `worker/{mod,dispatch}.rs` only account for 21 of them). Converting 21 of 159 to `lock_unpoisoned` does nothing for release builds and creates inconsistency.
- **Why this is fundamental:** One proposed always-on assertion (`actual_spent + refund == reserved_fuel`) is a host-crash bug triggerable by untrusted JS, and the flagship "zero `.unwrap()` on mutexes" hardening solves a non-existent problem in release while introducing an unsafe recovery pattern under unwind.
- **What to do instead:**
  - **Drop** `lock_unpoisoned` entirely. Keep `.lock().expect(...)` (or convert only the 3 genuine `Option::unwrap()` sites in `worker/dispatch.rs:792,801,817` into exhaustive `match` / typed enum dispatch).
  - Fix the fuel assertion to match the real invariant: `actual_spent <= reserved_fuel.saturating_add(vm.nested_overdraw_cap).saturating_add(DEFAULT_FUEL_SLICE as u64)` (or assert conservation directly inside `settle_fuel_reservation` on the signed delta `total_after == total_before - refund + overdraw`).
  - Keep `0028.003` focused on **§2.1 (`SnapshotDecodeBudget`)**, which is a real security/OOM win — and also fix `SnapshotCells::new` (`snapshot_validate.rs:28-35`), which allocates `tpl_idx` + `old_idx` + `entries` **without** charging `SnapshotDecodeBudget`! Consider **dropping §2.2** from LLP 0028 (or shrinking it to a tiny 50-line PR for `WireArtifactTable::assert_invariants` + the 3 `dispatch.rs` `Option` matches).

---

### 3. [LLP 0028.000] File-cap collision (`1,500` lines), broken CBMC macro assumption, and misdiagnosed "unbounded loops" in C fast paths
- **Evidence:**
  1. **File cap (`rules/RULES.md:21`, enforced by `scripts/caps.mjs:153-155`):**
     - `dispatch_abi.h` is **1,416 lines** on HEAD (only **84 lines** of headroom).
     - `dispatch_fast_inline.h` is **1,473 lines** on HEAD (only **27 lines** of headroom).
     - `dispatch_native.c` is **1,428 lines**; `dispatch_coll.c` is **1,428 lines**; `dispatch_fast_extra.c` is **1,425 lines**; `dispatch.c` is **1,438 lines**.
     - `0028.000` §2.1 proposes adding `IBEX_ASSERT` *and* all `OFF_*` constants for `Object`, `Array`, `Collection`, `String`, `SVA`, `Closure`, `Proxy`, `TypedArray`, etc. **directly inside `dispatch_abi.h`** — plus `IBEX_ASSERT` preconditions/postconditions in `dispatch_abi.h` / `dispatch_fast_inline.h` — and decomposing 1,334-line `ibex_try_call_native_fast` into ~15–20 static helper functions inside `dispatch_native.c` (each adding ~8–12 lines of signature/braces = +150–200 lines). That immediately blows past the hard 1,500-line `caps.mjs` limit on at least 3–4 files unless you introduce new C files and update `build.rs` (and note `ibex-aot/src/lib.rs:49-51` only embeds `dispatch_abi.h` + `dispatch_fast_inline.h`!).
  2. **Broken CBMC macro assumption (`0028.000` §2.2 lines 49-51 & §4 line 103):**
     - `0028.000` writes `#if defined(CBMC)` and claims `./scripts/verify-cbmc.sh` will run with `IBEX_ASSERT` enabled under `-DCBMC`.
     - Checking `scripts/verify-cbmc.sh:36-47` and `formal/cbmc/dispatch_abi_proofs.c:1-36`: **`verify-cbmc.sh` does NOT pass `-DCBMC`!** CBMC's built-in predefined macro is **`__CPROVER__`** (not `CBMC`). With `#if defined(CBMC)`, `IBEX_ASSERT` would silently compile to `((void)0)` under CBMC — giving **zero** CBMC assertion coverage while claiming 11/11 proofs verified it!
     - Furthermore, under `T1b`, `formal/cbmc/dispatch_abi_proofs.c` feeds **arbitrary nondeterministic cage bytes** directly into `dispatch_abi.h` helpers (e.g. `proof_inline_str_strict_eq_clamped` fills `cage[96]` with `nondet_u64()`). Putting `IBEX_ASSERT` inside any CBMC-harnessed helper (`dispatch_abi.h` / `dispatch_fast_inline.h`) on cage-derived values will immediately fail CBMC!
  3. **Misdiagnosed "unbounded loops" in `dispatch_fast_w18.c` (`0028.000` §1.4 line 27 & §2.3.5 lines 76-77):**
     - Checked `crates/ibex-vm/src/dispatch_fast_w18.c:425,429,493,558,650,722`:
       - Lines `493` and `650` (`while (stab[pos] >= 0)`) probe a **stack-local `int16_t stab[128]`** freshly initialized to `-1` with at most `alen <= 64` items (load factor <= 0.5, strictly outside the cage!).
       - Lines `425`, `429`, `558`, `722` (`while (buckets[pos] != SV_EMPTY)`) insert into a **freshly zeroed nursery hash table** just allocated two lines above, with `live_cnt <= 255` and `hcap` sized so `(live_cnt + 1) * 4 < hcap * 3` (load factor < 0.75).
       - All six `while` loops are **mathematically guaranteed to terminate** even under arbitrary in-cage input corruption (because `alen <= 64` and `live_cnt <= 255` are checked before entering, and the target table is freshly initialized to `SV_EMPTY` / `-1`). Meanwhile, the *actual* hash-probe loops reading existing cage hash tables (`dispatch_coll.c:59`, `dispatch_fast_extra.c:80,139,238`) **already** use bounded `for (uint32_t p = 0; p < hcap; p++)`!
       - Similarly, the `while (ecap < ...)` loops (`w18.c:377,382,528,532,689,693`) all run on inputs already bounded to `<= 510`, `<= 256`, or `<= 64` (`w18.c:350,355,462,597`), so `u32` shift overflow is already impossible there.
  4. **Generated `ibex_builtins_gen.h` misses `dispatch_fast_inline.h` (`0028.000` §2.1):**
     - `dispatch_fast_inline.h` has **13** raw `bid == NNNu` checks (`7u`, `33u`, `90u..97u`, `424u..441u`, lines 125–325), yet §2.1 forbids `dispatch_fast_inline.h` from including `ibex_builtins_gen.h` because of `ibex-aot` `include_str!`. So AOT's hottest inline builtin dispatch stays unguarded against `BuiltinId` drift unless `c_abi_parity.rs` also `_Static_assert`s the inline builtin IDs (or `dispatch_abi.h` defines a small subset locked by `c_abi_parity.rs`).
- **Why this is fundamental:** The highest-effort part of `0028.000` (splitting 1,334L/539L functions across 5 C files + rewriting 563 `ptr + N` offsets + "fixing" loops that are already bounded) collides with the 1,500-line `caps.mjs` cap, leaves CBMC macro checks silently disabled, and risks breaking PGO/inlining/register-allocation budgets (`<= 1.0× Hermes`) while missing real `T1b` attack surfaces.
- **What to do instead:**
  1. Fix the macro to `#if defined(__CPROVER__)` (and test that a deliberate `IBEX_ASSERT(0)` fails `./scripts/verify-cbmc.sh`).
  2. Keep `OFF_*` constants in a **new self-contained header `dispatch_cell_layout.h`** (or generate a small C header and embed/include it cleanly; `dispatch_abi.h` only needs `#include` if non-embedded, OR move `ibex_aot` helpers / cell offsets into `dispatch_cell_layout.h` also `include_str!`'d by `ibex-aot` — solving the 1,416/1,473-line cap problem cleanly). Lock every `OFF_*` AND every `BID_*` used in `dispatch_fast_inline.h` in `c_abi_parity.rs` via `offset_of!`.
  3. **Drop** the speculative "bound `w18.c` fresh-table loops" and **defer/narrow** decomposing `dispatch_fast_w18.c`/`w21.c`/`extra.c`. Do `ibex_builtins_gen.h` + `switch (bid)` on `dispatch_native.c` (splitting into `dispatch_native_str.c` / `dispatch_native_arr.c` if needed to stay well under 1,500 lines) + stricter C warnings (`-Wshadow -Wimplicit-fallthrough -Wundef -Wstrict-prototypes -Werror=return-type -Werror=implicit-function-declaration`).

---

### 4. [LLP 0028.002] Incomplete coverage of C→Rust slow-path boundaries and unbudgeted `RootScope::slice_to_vec` / `RootScope::root` aux-budget bypass
- **Evidence:**
  1. **Slow-path boundary coverage (`0028.002` §2.1 line 37):**
     - RFC proposes asserting root-stack balance in *"In `Vm::dispatch_native` (`vm.rs`) / `call_builtin` (`builtins.rs`)"* and *"In `slow.rs` slow-path entry/exit wrapper"*.
     - On `HEAD`:
       - `Vm::dispatch_native` is in **`crates/ibex-vm/src/host.rs:1252`** (not `vm.rs`).
       - `slow.rs` has **no** single entry/exit wrapper — it has 33 individual `pub unsafe extern "C" fn` functions calling `vm_from_state(state)` on entry, plus **26 more** `extern "C"` VM slow paths spread across `slow_calls.rs` (11), `compact_slow.rs` (6), `aot_rt.rs` (5), `fast_paths_w21.rs` (3), and `modules_rt.rs` (1) (total **59** VM slow-path FFI functions). Adding an exit check only in `slow.rs` misses `ibex_slow_call_native`, `ibex_slow_construct`, `ibex_slow_call_builtin`, `ibex_slow_iter_open/next/close`, and `ibex_aot_dispatch_interpreted` — the exact entry points where most builtins and allocations execute!
  2. **A subtle `RootScope` / `VmScratch` contradiction in `root.rs` itself:**
     - `0028.002` §1.4 & §2.2.3 calls out `vm_exec.rs:53` (`heap_args = (0..n).map(...).collect()`) as an unbudgeted `Vec<Value>` for `args.len() > 8` calls.
     - Yet `root.rs:334` (`RootScope::slice_to_vec`) **does the exact same unbudgeted `.to_vec()`** and is called in **10 places** across already-"migrated" files: `slow_calls.rs:194,269,303,410,453`, `proxy.rs:449`, `typed_array_es2024.rs:92,120,453`, and `promise_es2024.rs:40`! Fixing only `vm_exec.rs:53` leaves `fn.apply(null, hugeArr)` bypassing `max_heap_bytes` in `slow_calls.rs` and `proxy.rs`.
     - Even more fundamentally: look at `RootScope::root` (`root.rs:249-266`) and `RootScope::root_slice` (`root.rs:271-290`). Both call `self.vm.precheck_aux_growth(grow_bytes)` (which only latches OOM without returning `Err`) and then **unconditionally call `handles.push` / `handles.extend_from_slice`**, allocating unbounded Rust memory before the caller checks OOM.
  3. **False positive in the RFC's own leak audit (`0028.002` §1.2 line 22):**
     - `0028.002` cites `descriptor.rs:472-476` (`materialize_desc_obj`) as a confirmed `?` root leak. Reading `descriptor.rs:472-518`, lines 473–514 wrap the `?`s inside an immediately-invoked closure `(|| { ... })()`, then **unconditionally call `vm.pop_roots(d_r)` on line 516** before `res?` on line 517! (Meanwhile, `descriptor.rs:31,47,54,321,340,414,418,433` and `array.rs:153,269,366,387` **are** genuine leaks.) This shows the static regex audit had false positives; the actual runtime root-balance RAII guard will find the *real* set cleanly.
  4. **File-cap pressure on Tier 1 files:** `descriptor.rs` is 1,480/1,500 lines, `web_apis.rs` is 1,471/1,500, `es2024_wave.rs` is 1,462/1,500, `regexp_js.rs` is 1,449/1,500. Migrating `descriptor.rs` to `RootScope` replaces `vm.push_root` with `let mut scope = vm.root_scope();` and changes every `vm.` call to `scope.vm().` — where manual `pop_roots` was *missing* (the leak sites!), adding `RootScope` actually **adds** lines rather than shrinking them. Plan explicit splits if any of those four crosses 1,500 lines.
- **Why this is fundamental:** The root-balance assertion is the highest-value idea in the entire LLP 0028 suite, but putting it on the wrong files misses the actual FFI slow paths, and migrating to `RootScope::slice_to_vec` without fixing `slice_to_vec` itself preserves the exact `T2` unbudgeted `Vec` bypass the RFC claims to fix.
- **What to do instead:**
  1. Introduce a tiny RAII `SlowEntryGuard<'a>` returned by `vm_from_state` (or `Deref`/`DerefMut` wrapper on `&'a mut Vm` whose `Drop` asserts `self.roots.handles.len() == self.saved_root_depth` under `cfg!(debug_assertions) || self.heap.gc_stress`). That single 15-line change covers **all 59** `extern "C"` slow paths across `slow.rs`, `slow_calls.rs`, `compact_slow.rs`, `fast_paths_w21.rs`, `aot_rt.rs`, and `modules_rt.rs` automatically with zero release overhead!
  2. Add the same RAII depth-balance guard in `Vm::dispatch_native` (`host.rs:1252`), `call_value_inner` (`vm_exec.rs:26`), and `enter_closure_inner` (`vm_exec.rs:148`).
  3. Replace `RootScope::slice_to_vec` with `RootScope::try_slice_to_scratch` returning `Result<VmScratch<Value>, OutOfMemory>` (and use it in `vm_exec.rs:53`, `slow_calls.rs`, `proxy.rs`, `typed_array_es2024.rs`, `promise_es2024.rs`), closing the `T2` aux-budget bypass everywhere at once.

---

### 5. [LLP 0028 / 0028.001 / 0028.003] Structural & Governance Conflicts: Stale Baseline, Wrong `charge_aux`-Inside-GC Design, and Working-Set Drift
- **Evidence:**
  1. **Stale commit baseline & working-set plan (`0028` lines 15, 67, 86):**
     - All five documents claim baseline `06a87f6`, and `0028` §5 line 86 says *"Archive implemented `0019.002`, `0024`, `0026`–`0026.003`, `0027` links before linking `0028` + `0028.000`–`0028.003`"*.
     - Actual `HEAD` is `748be3f` (207 files / +22,863 LOC past `06a87f6`, including LLP 0026/0027/PR #8 binary-size optimizations). `llp/current/` **already** has 11 links (including `0028` and `0028.000`–`0028.003` — `0019.002`, `0024`, `0026*`, `0027` were already archived!). The `2,754,160 B` release binary baseline and benchmark numbers in `0028` §4 were taken on `06a87f6` and do **not** reflect `HEAD` (`748be3f`), invalidating the A/B land-or-withdraw gate until re-baselined on `HEAD`.
  2. **Charging `aux_bytes` inside GC (`0028.001` §2.1 line 44) causes self-inflicted terminal heap poisoning:**
     - `0028.001` proposes growing `gc_weak_cells` / `gc_weak_refs` via `try_reserve` + `charge_aux`, setting `oom = true` on failure.
     - Look at `gc.rs:569,579`: GC is specifically invoked **when `charged_bytes()` is ALREADY at `max_heap_bytes`**! Calling `self.charge_aux(delta)` inside `collect_major_inner` (`gc.rs:884-900`) when `charged_bytes()` is at or near `max_heap_bytes` (note `old_ptr` is growing during evacuation while `external_bytes` hasn't been swept yet!) will fail `charge_aux` (`gc.rs:359`), set `oom = true`, and **terminally poison a recoverable heap** (`gc.rs:1015-1022`: `self.poison()`) when a major GC would otherwise have freed megabytes!
     - Furthermore, look at `0028.001` §2.2 line 49: computing `max_passes = total_weak_entries + 2` up front doesn't even work because **new `WeakMap`/`WeakSet` cells are discovered and appended to `weak_cells` *during* the fixpoint loop** (`gc.rs:721,993`), so `total_weak_entries` increases dynamically across iterations!
  3. **Rule compliance check (`rules/NOT-DOING.md`):**
     - `0028` §5 line 87 frames this as a "Scope trade", but nothing in `0028` moves an item off `rules/NOT-DOING.md` (which is fine — hardening existing VM/GC/snapshot code is already on the doing-list, so no fake `NOT-DOING.md` scope trade is needed; just don't add new blocking checks or third-party deps, which the suite correctly respects).
- **Why this is fundamental:** Charging `aux_bytes` during major GC turns GC-under-memory-pressure (the exact time GC must succeed) into terminal heap corruption, and judging the land-or-withdraw benchmark gate against a stale commit (`06a87f6` vs `748be3f`) corrupts every A/B measurement.
- **What to do instead:**
  1. Re-capture `0028` §4's baseline on `HEAD` (`748be3f`) before implementing any sub-RFC, and update `0028` §5 to match the actual `llp/current/` state (11 of 15).
  2. In `0028.001`: use `Vec::try_reserve` (catching OS allocation failure) bounded by a static cap derived from `max_heap_bytes / size_of::<CollectionCell>()` (at most `max_heap_bytes / 32` weak collections can physically fit in the cage — no `charge_aux` during GC!). For the ephemeron loop bound, bound by **remaining un-evacuated cage bytes** (or simply assert the strict progress invariant `self.old_ptr > iter_start_old_ptr || weak_cells.len() > iter_start_weak_cells` on every `changed == true` iteration, plus a hard safety ceiling `passes <= max_live_cells`, where `max_live_cells = self.old_space_size / 8`). Since every `changed == true` pass strictly increases `self.old_ptr` by at least 8 bytes (or pushes a newly evacuated cell into `weak_cells`, which itself grew `old_ptr`), termination in `<= old_space_size / 8` passes is an **exact, unconditional mathematical invariant** that handles dynamically discovered `WeakMap`s cleanly!

---

## Per-Document Concise Action Plan

1. **LLP 0028 (`REVISE`):** Re-baseline §4 on `HEAD` (`748be3f`), fix the stale `llp/current/` note in §5, and tighten priorities so `0028.002` (root leaks) and `0028.001` (GC invariants + zero-alloc scratch) land first, followed by narrowed `0028.000` and `0028.003` (§2.1 only).
2. **LLP 0028.000 (`REVISE`):** Change `#if defined(CBMC)` to `#if defined(__CPROVER__)`; put `OFF_*` constants in a separate header (`dispatch_cell_layout.h`) so `dispatch_abi.h` (1,416L) and `dispatch_fast_inline.h` (1,473L) don't breach 1,500 lines; lock `dispatch_fast_inline.h`'s 13 inline `BID_*` values in `c_abi_parity.rs`; drop the misdiagnosed `dispatch_fast_w18.c` loop-bounding work; scope function splitting conservatively (start with `dispatch_native.c` -> `switch (bid)` + split files to stay under 1,500L, and A/B benchmark before touching `dispatch_coll.c`/`w18`/`w21`/`extra`).
3. **LLP 0028.001 (`REVISE`):** Split `verify_post_gc_invariants` into post-major (full linear scan + `externals` sum) vs post-minor (root-reachable + newly-promoted region `[scan_start, old_ptr)` only); remove mid-GC `charge_aux` (use `try_reserve` + cage-derived cap); also reuse `young_externals` scratch; replace the broken static `total_weak_entries + 2` bound with the exact `old_ptr` monotone-progress assertion + `old_space_size / 8` ceiling.
4. **LLP 0028.002 (`REVISE`):** Use a `SlowEntryGuard` from `vm_from_state` so root-balance assertions automatically cover all 59 `extern "C"` slow paths (not just `slow.rs`), plus `host.rs::dispatch_native`, `vm_exec.rs::call_value_inner`, and `vm_exec.rs::enter_closure_inner`; fix `RootScope::slice_to_vec` (`root.rs:334`) across its 10 call sites (not just `vm_exec.rs:53`); re-verify the 108 leak count with the runtime guard (dropping false positives like `descriptor.rs:472-476`); plan splits for `descriptor.rs`/`web_apis.rs`/`es2024_wave.rs`/`regexp_js.rs` where close to 1,500 lines.
5. **LLP 0028.003 (`REVISE` — keep §2.1, drop/shrink §2.2):** Keep `SnapshotDecodeBudget` in `snapshot_restore.rs` and extend it to cover `SnapshotCells::new` (`snapshot_validate.rs:28-35`). **Drop** `lock_unpoisoned` (harmful/no-op under `panic = "abort"`) and **fix or drop** the broken `actual_spent + refund == reserved_fuel` assertion (violated by nested overdraw fuel in `fuel.rs:246` / `tools/mod.rs:339`). Keep only the 3 `worker/dispatch.rs` `Option` matches and `WireArtifactTable::assert_invariants` if desired.
