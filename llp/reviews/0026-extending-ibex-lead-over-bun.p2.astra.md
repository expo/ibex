# Panel Review — LLP 0026 Suite (Pass 2, Blind)

- **Seat:** Seat 3 (wt 3) — Astra (`codex exec -s read-only -m gpt-6-astra -c model_reasoning_effort="high"`)
- **Date:** 2026-12-09
- **Targets:** `llp/0026-extending-ibex-lead-over-bun.research.md`, `llp/0026.000`–`llp/0026.003`
- **Verbatim output:**

---

| Document | Verdict |
|---|---|
| `0026` research | **READY** — no independent load-bearing blocker found. |
| `0026.000` selective AOT | **REVISE** |
| `0026.001` streaming / GC | **REVISE** |
| `0026.002` prover / autofix | **READY** — no remaining soundness blocker found. |
| `0026.003` leaf cache | **REVISE** |

Remaining blockers:

- **0026.000 — fallback detection relies on identifiers that do not survive as string operands.** [RFC:35](/Users/ccheever/projects/ibex3/llp/0026.000-selective-aot-leaf-and-cost-aware-auto-select.rfc.md:35) seeds closure traversal from references to `__ibxImpl` / `__ibx_raw_*`. These are lexical bindings, lowered to register/cell accesses ([lower.rs:853](/Users/ccheever/projects/ibex3/crates/ibex-compile/src/lower.rs:853)); the fallback IIFE contains neither identifier ([emit_seam.rs:553](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/emit_seam.rs:553)). Specify an emitted marker or compiler provenance that actually identifies the IIFE and its descendants; the proposed atom scan cannot guarantee exclusion.

- **0026.001 — nursery advice mixes offsets and lengths.** [RFC:47–48](/Users/ccheever/projects/ibex3/llp/0026.001-adaptive-external-gc-and-lazy-standalone-shims.rfc.md:47) defines a highest touched offset, then passes it as a length. [`advise_dontneed(start, len)`](/Users/ccheever/projects/ibex3/crates/ibex-heap/src/cage.rs:139) adds them. With the nursery beginning at 64 KiB, this can extend 64 KiB into old-space A, which is live on alternating major collections ([gc.rs:791](/Users/ccheever/projects/ibex3/crates/ibex-heap/src/gc.rs:791)). Define the watermark explicitly as a nursery-relative byte count, or subtract `nursery_start`, and bound the advised interval to the nursery.

- **0026.001 — the idle predicate does not match the event loop.** [RFC:52–54](/Users/ccheever/projects/ibex3/llp/0026.001-adaptive-external-gc-and-lazy-standalone-shims.rfc.md:52) treats `wait_next() == None` as full inactivity. It also occurs at timer deadlines and during stalled active network requests ([event_loop.rs:327–342](/Users/ccheever/projects/ibex3/crates/ibex-standalone/src/host/event_loop.rs:327)); long timer waits can delay the proposed 250 ms action. Specify an explicit idle predicate and bounded deadline. The allocation watermark also needs new telemetry: [`HeapStats`](/Users/ccheever/projects/ibex3/crates/ibex-heap/src/gc_telemetry.rs:103) contains none of the cited allocation fields.

- **0026.003 — cache validation remains vulnerable to directory replacement.** [RFC:42–43](/Users/ccheever/projects/ibex3/llp/0026.003-incremental-ibx-leaf-object-cache.rfc.md:42) checks the root with `lstat`, then accesses entries by pathname. An attacker-writable ancestor permits replacing that root between validation and access; `O_NOFOLLOW` on temporary files does not protect ancestor traversal. A forged Tier-A payload can carry a matching unkeyed checksum and bypass certification ([RFC:53](/Users/ccheever/projects/ibex3/llp/0026.003-incremental-ibx-leaf-object-cache.rfc.md:53)). Hold and validate a directory descriptor, perform reads/writes/renames relative to it, and reject symlink/nonregular cache entries.

Static review only; no files modified, shell commands run, or Pass 1 reviews opened.
tokens used
113,688
| Document | Verdict |
|---|---|
| `0026` research | **READY** — no independent load-bearing blocker found. |
| `0026.000` selective AOT | **REVISE** |
| `0026.001` streaming / GC | **REVISE** |
| `0026.002` prover / autofix | **READY** — no remaining soundness blocker found. |
| `0026.003` leaf cache | **REVISE** |

Remaining blockers:

- **0026.000 — fallback detection relies on identifiers that do not survive as string operands.** [RFC:35](/Users/ccheever/projects/ibex3/llp/0026.000-selective-aot-leaf-and-cost-aware-auto-select.rfc.md:35) seeds closure traversal from references to `__ibxImpl` / `__ibx_raw_*`. These are lexical bindings, lowered to register/cell accesses ([lower.rs:853](/Users/ccheever/projects/ibex3/crates/ibex-compile/src/lower.rs:853)); the fallback IIFE contains neither identifier ([emit_seam.rs:553](/Users/ccheever/projects/ibex3/crates/ibex-ts/src/emit_seam.rs:553)). Specify an emitted marker or compiler provenance that actually identifies the IIFE and its descendants; the proposed atom scan cannot guarantee exclusion.

- **0026.001 — nursery advice mixes offsets and lengths.** [RFC:47–48](/Users/ccheever/projects/ibex3/llp/0026.001-adaptive-external-gc-and-lazy-standalone-shims.rfc.md:47) defines a highest touched offset, then passes it as a length. [`advise_dontneed(start, len)`](/Users/ccheever/projects/ibex3/crates/ibex-heap/src/cage.rs:139) adds them. With the nursery beginning at 64 KiB, this can extend 64 KiB into old-space A, which is live on alternating major collections ([gc.rs:791](/Users/ccheever/projects/ibex3/crates/ibex-heap/src/gc.rs:791)). Define the watermark explicitly as a nursery-relative byte count, or subtract `nursery_start`, and bound the advised interval to the nursery.

- **0026.001 — the idle predicate does not match the event loop.** [RFC:52–54](/Users/ccheever/projects/ibex3/llp/0026.001-adaptive-external-gc-and-lazy-standalone-shims.rfc.md:52) treats `wait_next() == None` as full inactivity. It also occurs at timer deadlines and during stalled active network requests ([event_loop.rs:327–342](/Users/ccheever/projects/ibex3/crates/ibex-standalone/src/host/event_loop.rs:327)); long timer waits can delay the proposed 250 ms action. Specify an explicit idle predicate and bounded deadline. The allocation watermark also needs new telemetry: [`HeapStats`](/Users/ccheever/projects/ibex3/crates/ibex-heap/src/gc_telemetry.rs:103) contains none of the cited allocation fields.

- **0026.003 — cache validation remains vulnerable to directory replacement.** [RFC:42–43](/Users/ccheever/projects/ibex3/llp/0026.003-incremental-ibx-leaf-object-cache.rfc.md:42) checks the root with `lstat`, then accesses entries by pathname. An attacker-writable ancestor permits replacing that root between validation and access; `O_NOFOLLOW` on temporary files does not protect ancestor traversal. A forged Tier-A payload can carry a matching unkeyed checksum and bypass certification ([RFC:53](/Users/ccheever/projects/ibex3/llp/0026.003-incremental-ibx-leaf-object-cache.rfc.md:53)). Hold and validate a directory descriptor, perform reads/writes/renames relative to it, and reject symlink/nonregular cache entries.

Static review only; no files modified, shell commands run, or Pass 1 reviews opened.
