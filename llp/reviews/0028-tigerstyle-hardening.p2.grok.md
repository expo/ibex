# Panel Review — LLP 0028 Suite (Pass 2, Blind)

- **Seat:** Seat 5 (wt 5) — Grok (`grok -p ... -m grok-4.7 --effort high --disallowed-tools "bash,edit,write"`)
- **Date:** 2026-12-10
- **Targets:** Revised `llp/0028-tigerstyle-hardening.research.md`, `llp/0028.000`–`llp/0028.003`
- **Verbatim output:**

---

**0028 research: READY.** **0028.000: READY.** **0028.001: READY.** **0028.002: REVISE.** **0028.003: REVISE.**

The selective four-track split matches `748be3f`, `rules/RULES.md`, `rules/NOT-DOING.md`, and `TCB.md`. Two invariants in the rooting and snapshot RFCs are still false against that tree.

## 1. `0028.003` — `assert_heap_wf()` is prescribed before `VmState` is synced

`0028.003` §2.1 calls `vm.assert_heap_wf()` immediately after `restore_snapshot_regions` succeeds. On `748be3f` that check is a C/Rust lockstep assert (`aux_budget.rs:183-231`): `state.ept_entries`, `state.ept_len`, and `state.arena_ept_*` must equal the live External Pointer Table (EPT).

`restore_snapshot_regions` ends in `rebind_external_ptrs` (`gc_snapshot.rs:418-419`, `ept.rs:471-500`), which `clear_all_gc`s and then `set_gc_entry`s. The first external moves the EPT allocation. `snapshot_restore.rs` does not call `sync_state_from_heap` until line 478, after regexp recompile, module load, and lockdown. A debug or `IBEX_GC_STRESS=1` restore of any snapshot that has an external string, `ArrayBuffer`, or `BigInt` fails `assert_eq` on the stale `VmState` pointers. `assert_structural_invariants()` on the heap cursors is fine at the earlier point. `assert_heap_wf()` is not, until after line 478.

## 2. `0028.003` — untrusted `.ibs` still host-aborts

The suite rule (research §2) is that untrusted `.ibs` fails with `Err`, never `assert!`, because release is `panic = "abort"`. `restore_regions_commit` still does this on guest-controlled lengths (`gc_snapshot.rs:365`):

```rust
assert!((template.len() & 7) == 0 && (old_bytes.len() & 7) == 0, "snapshot regions must be 8-byte aligned");
```

`restore_snapshot_regions` always reaches that line. A snapshot whose template or old-space length is not 8-byte aligned aborts the host. Removing `SnapshotCells`'s `Index` panic does not close this path. Alignment has to be `VmError::Verify` before the commit, including the `RealmTemplate` entry that shares `restore_regions_commit`.

## 3. `0028.002` — drain-root exemption does not match the pause state machine

`0028.002` §2.1 tells `enter_closure_inner` to allow two extra roots when `state.pad0 == TURN_PAUSED_DRAIN_QUEUE`, and equates that with `allow_pause && OutOfFuel`. The research matrix repeats the exemption. `748be3f` does not work that way.

- The two roots are pushed in `begin_drain_phase` (`fuel.rs:815-819`), and only after `enter_closure_inner` has already returned `RunOutcome::Completed` (`fuel.rs:427`, `fuel.rs:571`).
- The `OutOfFuel` return (`vm_exec.rs:327-338`) does not push those roots, does not set `pad0`, and leaves the root stack unchanged. The caller then sets `pad0 = TURN_PAUSED_MODULE` (`fuel.rs:567-569`).
- During drain, `pad0` stays `TURN_PAUSED_DRAIN_QUEUE` while microtasks call `enter_closure_inner` again. Those calls must finish at the depth they entered. The two drain roots are already below that depth.

An assert that adds `+2` whenever `pad0 == TURN_PAUSED_DRAIN_QUEUE` false-fails every closure call in the microtask drain. Treating `OutOfFuel` as that window false-fails every fuel pause. `enter_closure_inner` should require the same root depth on completion, throw, OOM, and `OutOfFuel`. The drain pair stays owned by `begin_drain_phase` / `continue_drain_phase`.

`0028.000` and `0028.001` match the tree: the `clive`/`live_cnt` spin is real (`dispatch_fast_w18.c:380-429`) and the early `return 0` is before the nursery bump; `changed` is set only when `old_ptr` moves or `scan_minor_cell` / `scan_major_cell` pushes a weak cell, so the monotone check does not poison a correct fixpoint; post-major verification is limited to a successful compaction.
