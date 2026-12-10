# Panel Review — LLP 0028 Suite (Pass 2, Blind)

- **Seat:** Seat 2 (wt 2) — Fable (`claude -p --model fable --effort xhigh`)
- **Date:** 2026-12-10
- **Targets:** Revised `llp/0028-tigerstyle-hardening.research.md`, `llp/0028.000`–`llp/0028.003`
- **Verbatim output:**

---

## Verdicts

| Document | Verdict |
|---|---|
| 0028 research | **REVISE** — lockstep edits only (T2 claim in §1 item 3 and the 0028.002 matrix row); the core conclusion stands |
| 0028.000 C fast-path kernel | **READY** |
| 0028.001 moving GC | **READY** |
| 0028.002 rooting and scratch | **REVISE** |
| 0028.003 snapshots and agent | **REVISE** |

I read all five documents and checked them against the code at 748be3f; nothing was executed, so every finding is from reading code.

## Issues, most serious first

1. **0028.002 — the T2 inventory is wrong against HEAD.**
   - **Listed sites are already capped.** All 10 `slice_to_vec` sites, `vm_exec.rs:53` and `fuel.rs:516` copy call arguments. Bytecode `argc` is a `U8` (`ibex-bc/src/spec.rs:250`), and `apply_arg_count` caps apply/spread at `min(262,144, reg_stack.len())`, which is 65,536 (`builtins.rs:1132-1138`, `vm.rs:32`). That bounds each buffer at about 512 KiB.
   - **The acceptance test cannot show the bug.** `fn.apply(null, hugeArr)` throws `RangeError` at HEAD before allocating.
   - **The guest-sized allocations are mostly unlisted.** `collections_builtins.rs:64, 93, 177, 247` sit in the same function as `:78`, and there are about 13 other `Vec::with_capacity(len)` sites. `collect_iterable*` returns a plain `Vec<Value>` to its callers.
   - **`:78` is not a "dense array" path.** The branch has no elements-kind guard (`collections_builtins.rs:74-78`), and arrays have sparse storage (`array.rs:20-33`). `length` can therefore approach 2^32 with tiny storage, making `Vec::with_capacity(len)` a roughly 32 GiB request from a few bytes of JS. This is the real defect and it is worse than the RFC states.

2. **0028.002 — the guard's invariant is false on OOM exits, which contradicts the non-goal.**
   - There are 529 raw `push_root` calls across 53 files, and `alloc_gc(...)?` after `push_root` leaks roots on OOM (`descriptor.rs:28-30`, `array.rs:154-155`).
   - That leak is benign today: the heap is latched and realm reset clears the stack (`realm_template_reset.rs:550`).
   - The guard asserts on `Err` under debug and `gc_stress`, and the verification plan runs `oom_fuel_fuzz` under both. That either aborts the suite or forces the mass rewrite §3 rules out.
   - Fix: define the invariant as "balanced unless the heap is poisoned or status is terminal".
   - Smaller point: six `extern "C"` entries bypass `vm_from_state` (`aot_rt.rs:409, 425, 444`, `modules_rt.rs:1147`), so "every C→Rust boundary" is overstated.

3. **0028.003 — the budget limit is not derived from the validator's own cost.**
   - `(u32, ValidCell)` is 32 bytes. `SnapshotCells` therefore costs 1.5× `(tpl+old)` at baseline (`snapshot_validate.rs:28-32`), and 2.5× once the average cell is under 32 bytes and `entries` doubles.
   - Add the externals copy and tables, against a limit of 2× `max_heap_bytes`.
   - So either growth in `entries` is uncharged and the containment claim has a hole, or valid near-full snapshots fail restore with `OutOfMemory`. The second breaks agent checkpoint resume.
   - Fix: derive the constant from the worst valid case and add a near-full-heap round trip to the verification plan.

4. **0028.003 §2.2 and parts of 0028.001 — several assertions cannot fail.** Not blocking for 0028.001.
   - `debug_assert!(refund == reserved - actual_spent)` restates the line above it (`tools/mod.rs:331-333`).
   - `WireArtifactTable` length equality holds by construction (`worker/mod.rs:106-146`).
   - The ephemeron "progress" check is implied by how `changed` is set (`gc.rs:710-712, 721-723`).
   - The `external_bytes` sum is checked right after `gc.rs:1067` assigns that same sum.
   - The buffer reuse saves one allocation of about 1 KiB per pause of 96 µs or more.
   - None of these detects a defect reachable at HEAD, yet the research doc counts them among "real, concrete, reachable failure modes". Cut the agent half of 0028.003 or reduce it to unit tests.

5. **0028.000 — non-blocking: the lock proves less than claimed.** The `_Static_assert`s prove each macro equals the Rust offset, not that every raw `p + N` was converted, so a leftover literal still breaks silently on reorder. The `clive != live_cnt` bug and its fix check out, and the two other fresh-table probes (`w18.c:558, 722`) are bounded by construction.

Constraints hold: the working set is 11 of 15, there are no new blocking checks, and nothing moves off `NOT-DOING.md`.
