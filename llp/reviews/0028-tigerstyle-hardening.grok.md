# Panel Review — LLP 0028 Suite (Pass 1, Blind)

- **Seat:** Seat 5 (wt 5) — Grok (`grok -p ... -m grok-4.7 --effort high --disallowed-tools "bash,edit,write"`)
- **Date:** 2026-12-10
- **Targets:** `llp/0028-tigerstyle-hardening.research.md`, `llp/0028.000`–`llp/0028.003`
- **Verbatim output:**

---

The suite needs revision. The C fast-path and snapshot budgets are aimed at real code. The moving-GC pass cap and the “108 permanent root leaks” premise do not survive the source on this tree.

| Document | Verdict |
|---|---|
| LLP 0028 (research) | **REVISE** |
| LLP 0028.000 (C fast path) | **REVISE** |
| LLP 0028.001 (moving GC) | **REVISE** |
| LLP 0028.002 (VM rooting) | **REVISE** |
| LLP 0028.003 (snapshots and agent) | **REVISE** |

Proof counts in the research note match `TCB.md` (Verus 285, Lean 42, Z3 5+8, CBMC 11). `panic = "abort"` is release-only (`Cargo.toml:39` and `:47`). The five checks, the 1,500-line cap, and `<= 1.0× Hermes` are in `rules/RULES.md`. `ibex-aot` really embeds the two headers with `include_str!` (`crates/ibex-aot/src/lib.rs:49-51`), and 0028.000 correctly keeps generated headers out of them. `ibex_try_call_native_fast` really is the 1,341-line function at `dispatch_native.c:39-1380`. GC really does `Vec::new()` inside collection (`gc.rs:622`, `gc.rs:884-885`). Snapshot restore really budget-checks only `tc_len` (`snapshot_restore.rs:324-328`) and only then calls `validate_snapshot_image` (`snapshot_restore.rs:372`). I did not re-run the §4 benchmarks.

## 1. LLP 0028.001 — an ephemeron pass cap that stops early will drop live data

**REVISE.**

`collect_minor` and `collect_major_inner` run `while changed && !oom` (`gc.rs:650`, `gc.rs:906`). `changed` becomes true when a value evacuation advances `old_ptr` or when `scan_minor_cell` / `scan_major_cell` returns true, which is exactly when they push a newly reached `WeakMap` or `WeakSet` (`gc.rs:784-797`, `gc_snapshot.rs:53-65`). A chain of weak maps, each reachable only as the previous map’s value, needs one pass per link, and those maps are not in `weak_cells` when the loop starts.

0028.001 §2.2 sets `max_passes = total_weak_entries + 2` from that initial count and, once the cap is hit, “break safely”. After the minor loop the nursery is reset unconditionally (`gc.rs:759-763`). After the major loop, `oom == false` calls `finish_major_gc(true)` and keeps the to-space (`gc.rs:1015-1024`). A break that leaves `changed == true` therefore publishes a heap that still points at the nursery or the from-space.

Bound the loop by monotone progress, and treat a pass that sets `changed` without moving `old_ptr` or growing `weak_cells` as a fatal collector bug: poison the heap and return `Err(OutOfMemory)`, using the same path as the existing minor-to-major escalation (`gc.rs:731-734`). Keep walking while progress is still happening. The cap has to be “cells that can still be evacuated”, which is old-space size, not the weak-map count observed on entry.

The same RFC’s scratch plan does not fit a full heap. `charge_aux` refuses any growth once `charged_bytes()` is at `max_heap_bytes` (`gc.rs:358-364`). Today the weak-list `Vec` is ordinary process memory, which is why a full guest heap can still be collected. A reusable buffer capped at 4,096 entries cannot name every weak cell in a multi-megabyte old space (a collection cell here is 32 bytes). Charge a single scratch reserve when the heap is created, sized from `old_space_size`, and fail the mutator allocation that would exceed it. Keep the `mem::swap` of `remembered` (`gc.rs:623` currently `mem::take`s it and drops the reserved capacity). Leave the forwarding-pointer `panic!`s (`gc.rs:675`, `gc.rs:933`, `gc_snapshot.rs:99`) as fail-closed `Err` returns: those `extra` fields sit in the cage, so a release `assert!` is a host abort under the T1b model in `TCB.md`.

## 2. LLP 0028.002 — the `?` sites are not cross-turn leaks, and RootScope is already widely used

**REVISE.**

`push_root` returns the length before the push, and `pop_roots` truncates to that index (`vm.rs:701-732`). These frames already truncate every root pushed during the call, including roots left behind by `?`:

- `call_value_inner` always ends in `pop_roots(saved)` (`vm_exec.rs:36-120`).
- `ibex_slow_call_builtin` wraps the builtin in `root_scope()` (`slow_calls.rs:437-469`), and `RootScope::drop` truncates to the entry mark (`root.rs:359-363`).
- `ibex_slow_get_by_id` and `ibex_slow_put_by_id` pop after the property operation (`slow.rs:547-560`, `slow.rs:638-649`).
- `DISPATCH_OOM` returns out of the interpreter (`dispatch.c:1011-1018`). A guest `catch` cannot spin on it.

`alloc_array` really does `push_root` and then `alloc_gc(...)?` (`array.rs:152-153`), and `alloc_accessor_pair` does the same (`descriptor.rs:29-31`). Those imbalances die at the frames above. They do not pin objects for the life of the realm, and they do not walk the process into T2 aux exhaustion across caught `TypeError`s. `root_scope()` is also already used throughout `object.rs`, `proxy.rs`, `promise.rs`, `regexp_es2024.rs`, `array_generic.rs`, `typed_array_ops.rs`, and `string_es2024.rs`. The “rollout stopped after six files” claim in 0028.002 §1 is not the tree.

Put one watermark at `dispatch_native` and at every `extern "C"` entry that still has none. `ibex_slow_get_global_by_id` (`slow.rs:567-585`) and `ibex_slow_instanceof` (`slow.rs:294-302`) call into rooting code with no saved depth; that is the residual leak. Assert the watermark on both `Ok` and `Err`. Budget the two uncharged scratch vectors, which are real: `call_value_inner` collects a `Vec<Value>` for `args.len() > 8` (`vm_exec.rs:46-54`), and `collections_builtins.rs:78` does `Vec::with_capacity(len)` with no `charge_aux`. Leave the other manual `push_root` call sites alone. `descriptor.rs` is already 1,480 lines, so a file-wide rewrite has no room under `caps.mjs`.

## 3. LLP 0028.003 — the fuel invariant rejects legal overspend

**REVISE** the agent half. The snapshot half can stand.

`TaskBudget::settle_fuel_reservation` (`crates/ibex-agent/src/tools/mod.rs:327-341`) refunds only when `actual_spent < reserved`. When the turn spends more than it reserved, it charges the difference. When `max_total_fuel == u64::MAX`, reserve does not pre-charge at all (`tools/mod.rs:311-314`) and settle adds `actual_spent` afterwards. 0028.003 §2.2 requires `actual_spent + refund == reserved_fuel` for every finite reservation. That assertion fires on a path the budget type already implements.

Assert the relation the function actually implements: a finite pre-charged reservation ends with `total_fuel_used` increased by `max(actual_spent, reserved)` relative to the pre-reserve value, and an unlimited budget adds `actual_spent` once. The three `unwrap`s at `worker/dispatch.rs:792`, `:801`, and `:817` sit behind early returns that only reach those arms when the `Option` is `Some` (`dispatch.rs:551-583` and the `resume_spec.is_some()` guard at `:816`). A release poison path is also unreachable: `panic = "abort"` kills the process before another thread can observe a poisoned mutex.

Keep `SnapshotDecodeBudget`. Restore really does allocate from attacker-controlled counts before `validate_snapshot_image` (`snapshot_restore.rs:54-233`, then `:372`), and `Reader::bytes` only limits a length to the bytes already in the file (`snapshot.rs:198-209`). Charge variable payloads, especially `externals`’ `to_vec()` (`snapshot_restore.rs:185-186`), by their byte length. A `count * constant` misses that copy. `try_into().unwrap()` after `Reader::take(n)` cannot fail; it is the wrong panic to chase.

## 4. LLP 0028.000 — one assert bullet aborts on a cage the attacker owns

**REVISE** that bullet. The rest of the RFC matches the tree.

0028.000 §2.2 tells helpers to `IBEX_ASSERT(((uint32_t)v & 7u) == 0u)` and to check cell kinds before reading a header. The next bullet says a T1b attacker’s cage fields must `return 0`. Those are the same pointers. Cell headers and tagged values live in the cage (`TCB.md`’s in-cage attacker; CBMC already feeds corrupted cage bytes into these headers, `formal/cbmc/dispatch_abi_proofs.c:1-35`). An assert there becomes `abort()` in every `IBEX_C_ASSERTS=1` and CBMC build.

Assert kernel-owned state only: `vm`, `cage`, and `out_res` non-null, and `nursery_ptr` alignment and range on the bump cursor the kernel itself updates. Guest-derived pointers and kinds stay on the existing fail-closed `return 0` path. Generated `BID_*` constants, `_Static_assert`s in `c_abi_parity.rs`, probe loops that `return 0` at `hcap`, and leaving `ibex_dispatch_enter` (`dispatch.c:1142`) as one computed-goto frame are the right shape. Several of these files are already within a few dozen lines of the cap (`dispatch_fast_inline.h` is 1,473, `dispatch_abi.h` is 1,416, `dispatch.c` is 1,438), so new helpers have to be new files. `dispatch_abi.h` cannot grow a second generated include.

## 5. LLP 0028 — the research note adopts the two broken mechanisms

**REVISE.**

The skip list is right: do not touch the five Verus cores, do not split `ibex_dispatch_enter`, do not port the VM to Zig, and do not add a sixth blocking check. The tiering rule (cold boundary checks always on, hot checks compiled out of release, no `assert!` on guest-triggerable input under `panic = "abort"`) is the right adaptation of TigerStyle.

The matrix then sends implementation at the two mechanisms above: a bounded ephemeron loop that breaks out, and a 24-file `RootScope` migration justified by 108 permanent `?` leaks. Those are the load-bearing reasons the research note gives for 0028.001 and 0028.002. Rewrite those two rows to the fixes in §1 and §2, and rewrite the 0028.003 fuel row to the overspend rule in §3. The C fast-path row can stay, with the assert target narrowed to kernel-owned cursors.
