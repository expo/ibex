# Panel Review — LLP 0027 (Seat 5: Grok 4.7 xhigh)

- **Document:** `llp/0027-standalone-throughput-aot-scaling-and-cli-polish.rfc.md`
- **Reviewer:** `grok -m grok-4.7 --effort xhigh`
- **Date:** 2026-12-09

I'll review the draft RFC against the source it cites, read-only, and report only fundamental issues plus a verdict on workstreams A–F.The RFC's load-bearing claims are about profiles, AOT emission, the stub runtime, and Unicode. I'll check those against the code next.Workstreams B and E are aimed at fast paths that are already in the tree, and A changes a size profile that other artifacts share. C should ship, but for a different reason than the size story in the draft. D should be skipped. F should be only the property table.

## Verdicts

| Workstream | Verdict |
|---|---|
| A | **SCOPED DOWN** |
| B | **SCOPED DOWN** |
| C | **DONE** |
| D | **SKIP** |
| E | **SKIP** |
| F | **SCOPED DOWN** |

## 1. B.2 and E add fast paths that already run

`charCodeAt` (73), `startsWith`/`endsWith` (66/67), `indexOf`/`includes` (64/65), and `slice` (62) already return from `ibex_try_call_native_fast` in `dispatch_native.c`. The interpreter reaches that function from `L_call_native_slow` before any Rust builtin. `L_call_prop1_body` also inlines Latin-1 inline-string `charCodeAt`. `Set.has` (222) already returns from `ibex_try_call_coll_fast`.

The 27,202 `StringEndsWith` counts are `record_builtin_call` in `slow_calls.rs`, so the existing C guard returned 0 (two-byte, a string kind `str_raw_view` rejects, or arity). Pasting the same predicates into `ibex_aot_call_leaf_1` leaves those calls on the Rust path. `string_ends_with` itself is already a zero-alloc unit compare when both sides are strings. That counter cannot account for `tMd` 42.94 ms vs Bun 9.31 ms, and nothing in B–E targets `tAsmOverhead` (14.94 ms vs 2.68 ms).

**Instead:** one measurement of which `endsWith` / `slice` / `Set.has` predicate fails on S2a, then relax that guard. Keep a leaf inline only for `charCodeAt` on inline Latin-1, which the interpreter already special-cases and the AOT leaf does not. Drop E’s “add slice and Set.has” and the “under 2× Bun” gate until that profile exists.

Also scope B.4 down. `auto_select_manifest` already drops `FUNC_FLAG_CLASS_CTOR` when `num_functions > 96` (`select.rs` around line 271) and already bonuses `charCodeAt` / `slice` / `startsWith` / `endsWith` / `includes`. `GitIgnoreMatcher` still took half of a 128 KiB budget, so it was not excluded by that flag. The large-module seed with counted loops and `call_count <= 4` has no bytecode cap. Cap that seed. Do not hard-code S2a function names, and do not down-rank a flag the ranker already excludes.

Keep two parts of B. Switch the `num_functions > 96` gates in `emit.rs` (lines 208, 212, 272, and 294, not only 269) to `hints.compiled_fns.len()`. Auto-select bare `--aot` above 256 functions. `compact_calls` is also true when `call_count >= 5` or `code_len > 512`, so scanner functions stay on `ibex_aot_compact_call` after the threshold change. Same-object `GetById` CSE can come back. Inline calls will not.

## 2. A’s package override is the wrong lever and hits every `release-size` artifact

`dispatch.c` is already `-O3` in the size profile. `build.rs` drops only the seven helper TUs to `-Os`, and it decides that from `OPT_LEVEL`, not from the profile name. `[profile.release-size.package.ibex-vm] opt-level = 3` sets `OPT_LEVEL=3`, so the size-profile branch disappears and the whole C bundle is rebuilt at `-O3`. The same profile builds `libibex_aot_rt.a` for `ibex3c --aot-size` (LLP 0021.003, `scripts/build-standalone-stubs.sh --aot-rt-only`). The stub speedup and the size-optimized AOT runtime cannot be separated by a workspace package override.

**Instead:** under the existing size profile, compile those seven helper TUs at `-O2` or `-O3` and leave `OPT_LEVEL=z`. Re-measure the 364 ms vs 549 ms gap. Add a stub-only profile later only if the Rust `-Oz` of `ibex-vm` / `ibex-heap` is still the dominant remainder.

## 3. C’s “one library, all features” premise is false; ship the four libraries anyway

`ibex-standalone-aot-rt` defaults to `web-fetch`, `zlib`, and `crypto`. The stub script builds that single `.a`. It does not enable `net` or `sqlite`. `locate_aot_rt_lib` looks for `libibex_standalone_aot_rt-{cli,crypto,net,sqlite}.a` and falls back to that crypto library. `ibex build` still sets `FLAG_NET` / `FLAG_SQLITE` for those profiles, and `ibex_standalone_aot_main` exits 3 when the linked archive lacks the feature. Net and sqlite AOT binaries do not start. A cli binary links crypto, not tokio and sqlite, so 7.4 MiB → 2.6 MiB is not the delta of “stripping all features” against a 2.04 MiB `ibex-stub-cli`.

**Instead:** build the four archives the lookup already names, with the same feature sets as the stubs, copying each `.a` aside before the next cargo invocation overwrites it. Treat “net/sqlite AOT runs” and “cli does not link crypto” as the acceptance check. Measure the cli size; do not gate on 2.6 MiB.

## 4. D — skip both. Answers to the open questions

**Static scan: skip.** `URL`, `AbortController`, and `TextEncoder` come from `ibex_web_core::install`, which `install_cli_host_inner` always runs. The 1,171-line Streams/Fetch init is `install_web_fetch`, gated on `FLAG_WEB_FETCH`, which defaults on. A scan that treats `URL` as Fetch will not skip that init for ordinary CLIs. A scan that misses a computed `fetch` ships a binary whose `Headers` / `ReadableStream` are absent. `--no-web` already opts out. Lazy getters are the only sound alternative, and only after a boot profile shows `install_web_fetch` matters.

**mmap: skip.** `Module` keeps the bytecode as `bytes: Arc<[u8]>`, built from the owned `Vec` in `load_module_id`. There is no second bytecode image. The AOT entry also `.to_vec()`s its embedded bytes. An `mmap` of an uncompressed `IBEXBIN1` trailer does not change `phys_footprint` unless load stops copying and nothing writes those pages. The default trailer is gzip, which cannot stay file-shared. The multi-tab cost is one private heap copy of the `.ibc` per process, on top of the JS heap.

## 5. F — property table only. Answers to the open questions

**`\p{Default_Ignorable_Code_Point}`: do it.** `UnicodeProperty::parse_binary` has no `Default_Ignorable_Code_Point` alias. A compact range in `regexp_unicode.rs` is the right always-on fix and stays inside the size constraint.

**`String.prototype.normalize`: (c), skip it in `ibex-vm`.** Option (a) puts 60–150 KiB into every Exact3 `hello` and `ibex-cli`. Option (b) is the follow-up if a named package test fails, default off, not part of this RFC.

**`Intl.Segmenter`: opt-in `ibex-intl` only.** `icu_segmenter` is in `Cargo.lock` because `textwrap` depends on it. `ibex-intl` does not. Do not enable it in `ibex-standalone` by default. A few hundred KiB of ICU data fights the cli size goal in C. A feature or `--profile intl` is enough.
