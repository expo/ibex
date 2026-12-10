# Panel Review — LLP 0028 Suite (Pass 2, Blind)

- **Seat:** Seat 4 (wt 4) — Opus (`claude -p --model opus --effort xhigh`)
- **Date:** 2026-12-10
- **Targets:** Revised `llp/0028-tigerstyle-hardening.research.md`, `llp/0028.000`–`llp/0028.003`
- **Verbatim output:**

---

## Pass 2 verdicts: LLP 0028 suite (HEAD 748be3f)

| Doc | Verdict |
|---|---|
| 0028 research | **READY** |
| 0028.000 C fast-path kernel | **READY** |
| 0028.001 moving GC | **READY** |
| 0028.002 rooting and scratch | **READY** |
| 0028.003 snapshots and agent | **REVISE** |

Only one fundamental issue remains.

### Issue 1 (0028.003 §2.1.1): the snapshot budget is measured against `max_heap_bytes`, but valid snapshots can exceed it

The RFC assumes a valid `IBS0` can't be bigger than a small multiple of `max_heap_bytes`, and the memory it needs to decode and validate can't either. At HEAD neither is true:

- **Validation index size.** `SnapshotCells` (`snapshot_validate.rs:20-35`) allocates `old_idx` at half the old region's size, plus one 32-byte entry per cell (`(u32, ValidCell)`, `:5-12`). The smallest cells are 16 bytes, so the index costs about 1.5–2.5× the old region. A valid snapshot of a nearly full heap (old region close to `max_heap_bytes`) hits the proposed `2 × max_heap_bytes` limit from the index alone, before externals, atoms or shapes are counted.
- **Uncharged data.** Embedded `.ibc` modules (`snapshot_restore.rs:208-219`, loaded at `:461`) and the ShapeTable are never charged to `max_heap_bytes`. Neither appears in `kernel_aux_bytes_estimate` (`aux_budget.rs:52-83`), and `modules_rt.rs` never calls `charge_aux`. So the raw-input ceiling, `bytes.len() > max(4×max_heap, 16 MiB)`, rejects valid snapshots from small-heap VMs that carry large bundles.
- **What breaks.** A checkpoint import or `Vm::from_snapshot` call that succeeds on 748be3f would return `OutOfMemory`. A hardening RFC would cause a functional regression.
- **The real gap is the check order, not missing budget plumbing.** Each section's up-front allocation is already capped (`.min(64/1024/4096)`), and anything beyond that is paid for by bytes actually read from the input. Decode memory is therefore already proportional to input size, and callers cap input at 128 MiB (`worker/mod.rs:46`, `session/checkpoint.rs:15`). The defect is that the geometry check (`:398`) runs after `validate_snapshot_image` (`:373`).
- **Suggested fix.** Keep §2.1.2: check the regions against the target heap's `old_space_size` and `TEMPLATE_END` before validation. That alone bounds `SnapshotCells` to the target heap's size. Keep `try_new` with `try_reserve_exact` so allocation fails cleanly. Then either drop the raw-input ceiling or base it on region geometry plus input length instead of a multiple of `max_heap_bytes`. Mirror the change in the research doc's §1 item 4 and its matrix row.

### Checked against HEAD with no fundamental problems
- **0028.000:** The `clive != live_cnt` hang is real. `hcap` is sized from the in-cage `clive` (`w18.c:378-381`), while the probe loops at `:425` and `:429` insert `live_cnt + 1` entries, up to 255. Placing the early return before the mutations at `:389` is correct. The other probe loops (w18 `:558`/`:722`, `dispatch_coll.c` lookups) are already bounded. The `rebuild_hash_table` probe at `collection_hash.rs:500` is unbounded as claimed. Cells are `#[repr(C)]` with public fields, so `offset_of!` works, and the `c_abi_parity.rs` `format!` probe can carry the new `_Static_assert`s. The `VmState` fields the new asserts use (`nursery_start`, `frames_base`, `frames_end`) exist and live outside the cage.
- **0028.001:** In both ephemeron loops, `changed` is set only when `old_ptr` advances or a newly evacuated weak cell is scanned, so the progress check can't fire falsely. The template region is scanned as a root (`gc.rs:863-881`), so a linear post-major walk is sound. The geometry invariants match `Heap::new` and the `old_limit` writes at `gc.rs:842` and `gc_snapshot.rs:374`. Under `IBEX_GC_STRESS`, every allocation triggers a minor GC but only large allocations trigger a major one, so running the full verifier only after major GCs avoids the quadratic slowdown.
- **0028.002:** The `vm_from_state` count of 53 is exact (33 + 11 + 6 + 3). No slow path deliberately leaves roots for C to use later, so truncating in release is safe. The bounded-copy concern is real: `collections_builtins.rs:78` calls `Vec::with_capacity` with the JavaScript array length, so the RFC's fix there matters.

No document breaks `RULES.md` or `NOT-DOING.md`: no new blocking check, the working set is at 11 of 15, and implementer and date are present.
