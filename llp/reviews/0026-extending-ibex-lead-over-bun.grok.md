# Panel Review — LLP 0026 Suite (Pass 1, Blind)

- **Seat:** Seat 5 (wt 5) — Grok (`grok -m grok-4.7 --effort xhigh -p`)
- **Date:** 2026-12-09
- **Targets:** `llp/0026-extending-ibex-lead-over-bun.research.md`, `llp/0026.000`–`llp/0026.003`
- **Verbatim output:**

---

I'll review the five LLP drafts against the code they depend on, read-only, and check every load-bearing claim before giving a verdict on each.The drafts are loaded. Next I’ll check the cited line ranges and the benchmark numbers against the code they depend on.All five drafts need revision before they are safe to implement. The baseline totals in `bench/coding-harness/history/2026-12-09-179a7af.json` and `dx-2026-12-09.json` are mostly real, but several mechanisms below do not do what the drafts say they do, and two of the prover changes are unsound as specified.

| Document | Verdict |
|---|---|
| LLP 0026 | **REVISE** |
| LLP 0026.000 | **REVISE** |
| LLP 0026.001 | **REVISE** |
| LLP 0026.002 | **REVISE** |
| LLP 0026.003 | **REVISE** |

## Measurements the portfolio is standing on

`179a7af` on `darwin/arm64` matches the headline table for binary size, build time, S1, S3, S2b gzip peaks, and S4 `phys_footprint`. Two labels do not.

The S2a column is labeled `p99`. The headline milliseconds are `totalCpuMs` (Bun `8.635`, leaves `3.612`, hybrid `4.438`). The parentheticals are `p99Ms` (`0.170`, `0.039`, `0.047`). The 22% hybrid regression is real on CPU time. It is not a p99 of 4.4 ms.

S2a wire size is `3,106,192` bytes (`~2.96 MiB`), not `~4.5 MiB`. The “~8 collections at a 512 KiB floor” estimate is high.

The `~600 ms` verify plus `~420 ms` clang split for the `1,017.4 ms` leaves build is not in the saved report. The same entry built as `ibex-interp` in `766.6 ms`. Leaves-only is that path plus about `250 ms`. A warm cache cannot turn `1,017 ms` into `250 ms` unless it also removes bundling, IBC embed, and the link against `libibex_standalone_aot_rt.a`.

`--aot-leaves-only` does not AOT-compile JavaScript. `build_aot_cli_binary` emits a small driver, embeds `ibex_standalone_ibc_bytes[]`, clang-compiles each leaf, and links the prebuilt runtime (`helpers.rs`). The driver and the runtime link run on every build. Tier B does not cover them.

The zone breakdown “`3.45 MiB` Malloc Small / `192 KB` cage” is not in the repo. S1 peak footprint for leaves is `5.88 MiB`. I cannot confirm the zone split from source.

## LLP 0026 — REVISE

The portfolio choice (fix selective AOT, do not auto-promote pure JS to `.ibx.ts`) matches the code. The document is not ready because it treats the four child designs as sufficient to hit the acceptance bar, and it repeats the bad S2a label, the `4.5 MiB` wire size, the unsourced `600+420` split, and the Malloc Small causal story.

Concrete changes:

- Relabel S2a as `totalCpuMs`, with `p99Ms` in parentheses. Cite `totalBytes: 3106192`.
- Replace the `600/420` split with the measured gap: interp `766.6 ms`, leaves `1,017.4 ms`, hybrid `11,620 ms`.
- Mark the Malloc Small story as an uncommitted profile, and point the footprint work at the mechanism that can actually return pages (below).
- Change the child targets so 0026.001 and 0026.003 are not “Do” until their metrics are recomputed against interp-dominated build time and against `io-ibex.ts`, which imports `node:fs`, `node:crypto`, and `node:sqlite` at evaluation.
- Keep the global bar (`run-bench.mjs --save`, `dx-score.mjs --save`, `0/14` false accepts). Drop any child success number this document cannot derive from `179a7af`.

## LLP 0026.000 — REVISE

The seed bug is real. `auto_select_manifest` only skips the entry and the name `"<script>"` (`select.rs:180`). `ScopeKind::name` really does emit `<async_gen_step>`, `<export_get>`, `<mod_run_dep>`, and the rest of that family (`scope.rs:247-272`). `auto_select_manifest` really does keep at most 48 functions and `20_480` bytecode bytes (`select.rs:394-398`). Full AOT already drops module glue only when `compile_mask` is `None` (`lib.rs:143-158`), so a selective mask does not get that skip.

The proposed filters do not remove the function the draft blames.

`walkSorted` has loops. On a 192-function module, `large_module` is true and hop 0 still pulls any called function up to `1024` bytes, or `2048` if it is a direct closure (`select.rs:347-377`). The new hop rule only drops `!has_loops && compute < 16`. A directory walker stays. The new seed rule `compute >= call_count * 16` never sees it if it arrived by hop expansion. Host calls only increment `call_count` when they are `Call*` / `Construct` (`select.rs:235-266`). A `GetById` plus a later call, or a host opcode outside that set, stays invisible. Filtering seeds will not move the `55.2 KiB`.

The `~18×` pre-cap will not either. `2.5 × 128 KiB = 320 KiB`. The two functions already measured at `49.9 + 55.2 KiB` both fit under that cap, so Clang still compiles them. `plan_selective_aot` already has a pre-cap, and it only runs when there are more than 48 candidates (`select.rs:765-787`). Auto-select never reaches it. An `18×` drop rule can also discard a function whose real `.text` would have fit, which changes the packed set.

The empty-selection fast path cites the wrong code. `fns.is_empty()` at `lib.rs:869` only skips an empty shard inside an AOT module that is already being emitted and measured. The path that actually emits zero JS AOT functions is `sel_opts.leaves_only` in `helpers.rs:80-81`, which never calls `plan_selective_aot`. An all-false mask still measures an object and can fail closed when the minimal object exceeds the budget (`select.rs:889-896`).

`__ibxTrap` and `__ibxCheckDisjoint` are JavaScript emit helpers (`emit_js_rt.rs`), not `ScopeKind` names. Excluding them by bytecode name does nothing unless the bundled wrapper actually contains those functions. The measured report did not list them.

Concrete changes:

- Exclude the full `ScopeKind` synthetic set in both seed selection and hop expansion: the names in `scope.rs:247-272`, plus `<ibex-module-graph>`, `<mod_run_dep>`, `<mod_import_lazy>`, `<mod_resolve_ns>`, and the bundler helpers `__toESM`, `__commonJS`, `__export`, `__copyProps`, `__reExport`. Do not exclude `next`, `return`, or `throw`. Those strings are also user functions.
- Apply the host/call ratio to hop targets that have loops, and count the actual opcodes `walkSorted` uses for `fs.readdirSync`. Confirm with `--aot-text-report` that `walkSorted` is absent. If it is still present, the ratio is on the wrong opcode.
- Delete the `18×` / `2.5×` pre-cap, or retarget it so a single candidate whose lower bound already exceeds the budget is not sent to Clang. Keep the existing measured packer as the only source of the final mask.
- If the mask is empty, call the existing `leaves_only` driver. Do not rely on `fns.is_empty()`.
- Add one regression on a module that uses async generators for real work, so dropping `<async_gen_step>` is measured outside the harness.

## LLP 0026.001 — REVISE

The `4 MiB` floor is real, and it is re-applied after every major GC and on snapshot restore:

```1028:1032:crates/ibex-heap/src/gc.rs
self.external_gc_threshold = (live_count * 2).max(4096);
self.external_gc_bytes = new_ext_bytes
    .saturating_mul(2)
    .max(4 * 1024 * 1024)
    .min(self.max_heap_bytes / 2);
```

`gc_snapshot.rs:388` sets `(max_heap_bytes / 2).min(4 MiB)` again and ignores the live external size. Changing only the initializer at `gc.rs:150` is a no-op after the first collection or the first `IBS0` restore.

`advise_dontneed` does not touch those bytes. It `madvise`s the cage from-space (`gc.rs:1041-1043`, `cage.rs:135-154`). `MADV_FREE_REUSABLE` is explicitly about the cage mapping, which the draft itself says is `192–304 KB`. Fetch bodies go through `alloc_array_buffer_from_box` → `alloc_external_gc` (`typed_array.rs:99-108`), so they are `Box<[u8]>` in libmalloc, at every size, not only `> 16 KiB`. Freeing a `Box` returns the block to the magazine allocator. Malloc Small and Medium stay charged to `phys_footprint`. A lower GC threshold plus an idle `collect_garbage()` does not implement the S4 metric.

Idle GC is also on the wrong object. `run_until_idle` takes `&self`, and `CliHostHandle` only stores `root_idx` (`host/mod.rs:95-102`). A timestamp needs interior mutability, and `pump_once` parks through the same `wait_next` path and would skip it. The `250 ms` gate skips the reclaim when a burst finishes faster than that.

Lazy shims miss the benchmark. `bench/coding-harness/shims/io-ibex.ts` imports `node:fs`, `node:path`, `node:child_process`, `node:crypto`, and `node:sqlite`. The bundler evaluates `globalThis.__ibex_node_modules[key]` at module init (`bundler.rs:649-668`). Crypto and sqlite getters fire before S1. `CLI_EXTRAS_IBC` is one bundle for zlib and crypto, so importing `node:crypto` still runs zlib. `cli_core.js:677-684` already installs concrete `node:events`, `node:stream`, `node:timers`, and `node:timers/promises`. Getters for those keys would hide the working objects.

`performance` and `process.nextTick` are where the draft says they are (`cli_utils.js:507`, `cli_core.js:593`). That part is fine. `IBS0` restore does not re-run shim init. `attach_restored_cli_host_inner` only rebinds the dispatcher and calls `refreshRuntime` (`host/mod.rs:347-367`). A host-side loaded-flag would reset across restore and double-init. The flag has to live on the snapshotted handle. The bench does not pass `--snapshot`, so this does not move S4.

Concrete changes:

- Stop claiming `advise_dontneed` reclaims Malloc Small. External payloads that must leave `phys_footprint` need an allocator that can `MADV_FREE_REUSABLE` the buffer itself, or the success metric has to move to a counter the cage path actually affects.
- Apply one formula in all three places: init, post-major-GC (`gc.rs:1029`), and snapshot restore (`gc_snapshot.rs:388`). Use the post-sweep `external_bytes`, not the pre-sweep value.
- Keep `CLI_CORE_IBC` and `CLI_FS_PATH_IBC` eager. Lazy-load only bundles the entry does not touch. Split crypto from zlib if crypto imports should not pull zlib.
- Do not install getters over keys `cli_core.js` already defines.
- Put `_loadedShims` on the snapshotted handle. Re-register `OP_LOAD_SHIM` in `dispatch_cli_host` with an opcode that does not collide with `1..=69`. Add a test that restores an `IBS0` taken before sqlite is touched, then touches `node:sqlite` once.
- Retarget S4. With this harness, utils-only laziness is the only shim win. State that, and drop the `>= 20%` claim until a profile shows those bytes in the `N=10` delta.

## LLP 0026.002 — REVISE

This is the draft that can accept a false program. The `0/14` gate on the unfixed corpus is not enough, because the new rules change what the fixed corpus proves.

**Modulo is already implemented, and specimen 06 already repairs.** `verify_t1_eval.rs:1017-1050` records, for `a >= 0 && b >= 1`, both the interval and the relational edge `result <= b - 1` (`add_diff(dv, b, b.off - 1)`). Bare `%` is rejected by design at `check_expr_ops.rs:288-315` with a `TextEdit` to `imod(...)`. `dx-2026-12-09.json` shows `06_ring_buffer_modulo_idx` has only `IBX1012`, and `--fix-dry-run` already yields `fixVerifiedClean: true`. Allowing bare `%` reverses the LLP 0020 ban to move a metric that the existing repair already moves. The sentence “DBM does not record `0 <= (a % b) < b`” is false for `CheckedImod`.

**The midpoint rule already exists for a different expression.** `recognize_midpoint` (`verify_t1_eval.rs:1146-1213`) accepts `lo + ((hi - lo) >> 1)` and `lo + ((hi - lo) >>> 1)` when `0 <= lo < hi <= I32_MAX`, and `apply_assign` installs `lo <= mid <= hi - 1` (`947-966`). Specimen 05 writes `((lo + hi) >>> 1) | 0`. That is a checked `i32` add (`verify_t1_expr.rs:155-208`) followed by `>>>` and `| 0`. `requires(len <= 1073741824)` allows `lo + hi` up to `I32_MAX` only when `lo < hi` is used relationally. Independent intervals see `[0, 2^30] + [0, 2^30] = [0, 2^31]`, which does not fit in `i32`.

The unsigned-add claim is the wrong contract for this operator. Two non-negative `i32` values sum to at most `2^32 - 2`, so a `u32` add does not wrap. The `i32` add does wrap once the sum exceeds `I32_MAX`. Certified `+` traps unless the overflow obligation is discharged. Inferring `lo <= mid < hi` from the `u32` identity without a specified lowering either leaves `IBX2013` in place, or marks the add unchecked while the compiler still emits a trapping or wrapping `i32` add. Those are different operations. `| 0` is also outside `recognize_midpoint`. The rule has to match the whole RHS.

The negative test is the wrong witness. `((-1 + 1) >>> 1) | 0` is `0`, and `-1 <= 0 < 1` holds. A rule that illegally assumed non-negativity would still pass this test. `lo = -1`, `hi = 0` yields `ToUint32(-1) >>> 1 = 2147483647`, which is not inside `[lo, hi)`.

**Counted `for` is a real parse gap, and the draft under-specifies the IR.** `try_lower_counted_for` requires the test LHS to be the induction variable and the update to be `++` or `+= K` (`check_stmt_for.rs:44-80`). `i + 1 < len` and `i = (i + 2) | 0` fall through. `CountedFor` has no `limit_offset` field (`check_stmt_for.rs:191-204`). The C emitter widens the counter to `int64_t` (`emit_c.rs:1388-1416`). Lowering `i + C < limit` to that `int64` loop matches the emitter. It does not match a checked `i32` add, which traps, and it does not match JavaScript `f64` if `C` overflows `i32`. “Match TypeScript 100%” and “match the certified `i32` add” cannot both be the spec.

The bounds fact has to be installed by the loop verifier, not only recognized in the parser. If the lowered loop forgets the `+ C`, `i < len` does not prove `buf[i + 1]`. If it rewrites the limit to `len - C` without a no-underflow proof, `limit = i32::MIN` changes the trip count. `K` and `C` need to stay in `1..=1024`, the update form needs to be exactly `(iv ± K) | 0` on an `i32` induction variable, and `invalid-must-reject/14` (`i < len` reading `buf[i + 1]`) and `12` (stride-2 store) have to stay rejects. Those two files are the actual overflow tests. The draft’s `buf[i + 2]` test is necessary and not sufficient.

**`decreases(hi - lo + 1)` is a real gap. The fix is aimed at the wrong layer.** `prove_while_decreases` returns false unless the measure is a subtraction or a single linear variable (`verify_summary.rs:816-848`). `hi - lo + 1` is an addition, so specimen 09 never enters the path-sensitive checker. That checker already demands every backedge, including `continue`, and it already steps `if` branches separately (`901-960`). A join that “preserves `step >= 1`” is not what rejects 09.

`extract_var_plus_interval` drops the relational step when the sum does not fit in the result type (`verify_t1_eval.rs:1126-1135`). Specimen 08’s `i + step` with `step ∈ [1, 4]` and `i` up to `len - 1` overflows `i32` when `len` is near `I32_MAX`. The same add is the condition `i + step > len`, so `IBX2013` remains after a decreases-only fix. `08` currently has `proved: 0` and codes `IBX2002`, `IBX2007`, `IBX2013`. `09` has `IBX2007` and `IBX2013`. `hi - lo + 1` overflows `i32` when `hi - lo == I32_MAX`. A mathematical `i128` decrease that ignores that trap reports termination for a program that still fails `no-trap`.

**The three-variable slice is the right kind of fact and the wrong side condition.** `di + runLen - dstCap <= 0` is not a DBM edge. It belongs in `LinFactStore`, and it has to survive a `for` that does not assign `di`, `runLen`, or `dstCap`. Recording it from a wrapping compare is unsound: `di = 2000000000`, `runLen = 2000000000`, `dstCap = 100` makes the `i32` sum negative, the guard does not return, and `dst[di + k]` is out of bounds. The fact is valid only on the continuation where the checked add did not overflow. Specimen 03’s outer loop is a `while`, not a counted `for`, and it already avoids `IBX2007`. The inner `for` is ordinary. Killing the fact when `di` is assigned in the inner loop is required. The draft says that. It also has to kill the fact when `runLen` or `dstCap` is assigned.

**The autofix launders a must-reject.** `--fix` applies `Diagnostic` `TextEdit`s (`diag.rs:355-384`, `ibx_cli.rs:754-777`). It does not read `RepairPacket.suggested_patches`. `strengthen_requires` is an explain-packet whose text is whatever `missing_bridge` the prover printed (`repair_packet.rs:468-487`), and it is suppressed for local indexes. Wiring that packet does not produce `requires(len >= 0 && len <= buf.length)`.

`01_read_write_only_out_meta.ibx.ts` reads `outMeta[1]` before any write. Rewriting `Out` to `InOut` makes `--fix-dry-run` report `fixVerifiedClean` because `dx-score.mjs` only re-verifies the patched text. The read of a write-only buffer becomes a legal read of caller memory. That is a different contract. `03` and `04` are different: adding `requires(len <= buf.length)` or `requires(len <= out.length)` is the repair the file’s own comment describes, and it strengthens the caller obligation instead of permitting a new read. `06` must not be counted again. Its repair already exists.

Concrete changes:

- Delete the bare-`%` language change. Keep `IBX1012`. Do not count specimen 06 as new verified-clean work.
- For specimen 05, either rewrite the corpus to the existing `lo + ((hi - lo) >>> 1)` form, or specify one lowering: `uint32` add, logical shift, then `| 0`, with the `i32` overflow obligation discharged only for that lowering, and with the relational edges copied through `| 0`. Replace the negative test with `lo = -1`, `hi = 0`. Also keep a case where `0 <= lo <= hi` but `lo + hi > I32_MAX` (`lo = hi = 0x60000000`) and show the emitted code does not use a trapping `i32` add.
- Extend `CountedFor` and every emitter and verifier that matches on it. The body fact is `iv + C < limit` in `int64`, with `limit - C` used only when `limit >= I32_MIN + C` is proved. `14_lookahead_plus_one_oob` and `12_double_stride_oob_write` stay rejects.
- Extend `prove_while_decreases` to accept `Sub` plus a constant, and require the measure expression’s overflow obligation to be proved before the decrease is accepted. Do not replace the per-backedge check. For specimen 08, prove `i + step` does not overflow, or split the range so the residual `IBX2002` / `IBX2013` are actually discharged. Re-score before claiming `7/10`. `08` can miss the bar on the current text.
- Insert `di + runLen <= dstCap` only after the add is proved in range, and drop it if any of the three variables is assigned. The negative test where the inner loop assigns `di` stays.
- Implement `IBX1044` and missing-`requires` as explicit `TextEdit`s. Do not auto-apply `Out` → `InOut` on `invalid-must-reject/01`. A repair that makes a must-reject file verify by widening a write-only parameter is not a certified repair. Do auto-apply the requires edits for `03` and `04`, then re-verify, and add a negative edit that must not fire when the index is a local.

## LLP 0026.003 — REVISE

There is no cross-build cache today. `native_resolver.rs:161-163` caches `(path, allow_native)` only inside one process. `link_c_with_runtime_and_ibx_leaves` compiles leaves one at a time (`lib.rs:1094-1142`). Parallel `clang -c` already exists for AOT shards (`lib.rs:899-927`). It was not extended to leaves. That part of the draft is accurate.

The success criterion is not. Leaves add about `250 ms` on top of a `767 ms` interp build. The leaves-only driver recompiles the embedded bytecode array and relinks `libibex_standalone_aot_rt.a` on every build. Caching three `.o` files and compiling them in parallel cannot produce a `<= 250 ms` warm build. “Bit-identical final binary” is also false as a cache property: the stem is `ibx_leaf_{leaf_idx}_{stem}` (`native_resolver.rs:182-190`), so symbol names depend on discovery order, and the driver C changes whenever the bundle does.

The key is too weak for a certified compiler.

- A second “fast Oxc import scan” will drift from `check_and_certify_path`. Missed `export *`, path aliases, or a non-`.ibx.ts` import leaves a stale leaf in the cache. The certifier has to emit the depfile, and the key has to hash every path it actually read.
- `mtime + size` of the `ibex` binary collides, and `IBEX_BUILD_GIT_SHA` is empty on local dirty builds. The fingerprint has to be a hash of the compiler binary, or a build id baked into that binary. The draft’s “or” allows the weak choice.
- Leaf C includes runtime headers. `clang --version` plus the leaf bytes misses an SDK or header change. Hash the preprocessed input, or the header bytes the emit includes.
- A well-formed file at `<sha256>.o` is linked even if nobody produced it from that C. Corrupt JSON is ignored. Malicious JSON is not. `rename` over a planted symlink in a shared or `/tmp` cache is a local code-execution hole. Certified builds cannot trust this cache.

Concrete changes:

- Change the warm target to the leaf delta: warm leaves build `<=` cold interp build plus a small link, or publish a phase split and set the leaf-only budget from it. Drop `<= 250 ms` for the whole `ibex-leaves` binary.
- Key Tier A from the certifier’s depfile and a cryptographic compiler id. Re-prefix symbols at hit time, or include `leaf_idx` and accept order-dependent misses. Do not run a parallel import scanner.
- Cache the verified C text. Compile it, or verify a cached `.o` by compiling and comparing. Create temps with `O_EXCL | O_NOFOLLOW` in a `0700` directory owned by the current user. Refuse a world-writable cache.
- Include preprocess inputs, `optimize_size`, `ubsan`, and `target_cpu` in the object key. The draft has the last two and misses headers and `-Os` versus `-O3` (`lib.rs:1101-1106` already switches on `opts.optimize_size`).
- Keep `--no-cache` as the certified default until the object is verified, and test a truncated file, a flipped bit in a well-formed `.o`, a changed imported `.ibx.ts`, and a rebuilt `ibex` with the same file size.

## What I would cut

Cut the `18×` candidate pre-cap, the bare-`%` revival, the `Out` → `InOut` autofix on must-reject files, and the claim that cage `advise_dontneed` shrinks Malloc Small. Narrow 0026.003 to “stop recertifying unchanged leaves,” and narrow 0026.001 to “return external-buffer pages” before any more shim work. The selective-AOT name filter and the counted-`for` / `decreases(hi - lo + 1)` / in-range three-variable fact are the pieces worth implementing once the side conditions above are in the text.

This is one read-only review of the drafts against the tree. I did not modify any files, and I did not run the bench again.
