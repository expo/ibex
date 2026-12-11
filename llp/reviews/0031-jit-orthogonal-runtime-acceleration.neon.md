# Panel Review — LLP 0031 (Pass 1, Blind)

- **Seat:** Seat 1 (wt 1) — Neon (`google/gemini-4-neon`, read-only blind research subagent)
- **Date:** 2026-12-11
- **Target:** `llp/0031-jit-orthogonal-runtime-acceleration.rfc.md`
- **Verbatim output:**

---

### Seat 1 (Neon) — Blind Panel Review of LLP 0031

**Overall Verdict: `REVISE`**

Most of the code-level baseline findings in §2 are verified against `HEAD` (`a92c086`) — specifically the double round-trip in `http_server_ops.rs` → `cli_http_server.js` → `make_server_request`, the wasted `new Request(url)` / `new Headers()` + FFI header re-validation in `web_fetch_http.js`, the byte-loop `Buffer` implementation in `cli_core.js`, the per-call SQL re-prepare / `Vec<Vec<SqlValue>>` materialization in `sqlite_ops.rs`, and the `.to_vec()` copy in `extract_bytes`.

However, auditing the RFC against the actual codebase and governance files exposes **five fundamental issues** — one soundness bug, one governance contradiction, two broken/mismatched design claims in the implementation plan, and one missing JS-layer copy bottleneck that invalidates part of the B5/R4 thesis.

---

### Fundamental Issues (Most Serious First)

#### 1. 2-Pass Capture-Group DFA (`[start..end]` slice NFA) Is Unsound Under ECMA-262 Semantics — and Also Breaks `RegExp` Fuel/DoS Assumptions
* **Where:** §2 B6 (lines 72–76), §4 Slice 1D (line 138), §5 Fork 4 (line 163), audited against `crates/ibex-vm/src/regexp_dfa.rs` (`build_ascii_dfa`, lines 244–664) and `crates/ibex-vm/src/regexp_exec.rs`.
* **Why it is fundamental:**
  Running a capture-free `AsciiDfa` to find `(start, end)` and then executing the backtracking NFA on the sliced window `hay[start..end]` violates ECMA-262 leftmost-first capture semantics in **multiple** ways, even when `exact_end == true` and without lookarounds:
  1. **Internal capture boundaries differ even when total `(start, end)` is identical.** Consider `/^(a|ab)(b|)$/` on `"ab"`: `exact_end` is true (anchored EOF / fixed end), so the DFA returns `(0, 2)`. Wait — here both `(0, 2)` and `(0, 2)` have the same span, *but* slicing `hay[start..end]` changes what `$` (and multiline `$` if added) sees when `end < hay.len()`! If the pattern has an alternation `(foo|foo$)` or optional trailing `$` or `\b`, slicing truncates `hay.len()` to `end`, making `$` spuriously match at `end` when `end < hay.len()` in the original string.
  2. **More fatally, `exact_end` itself is false for almost all capture-bearing real patterns with alternations or non-greedy quantifiers.** In `regexp_dfa.rs:291–307, 649–653`, `exact_end = only_eof_accept || is_prefix_free || !saw_user_split`. Any alternation like `/(a|ab)/` or non-greedy `/(.*?)x/` sets `saw_user_split = true`, so the DFA finds the *longest* match end (`ab`), whereas ECMA-262 requires the *first* alternative (`a`). Running the NFA on `hay[0..2]` for `/(a|ab)/` returns `"a"` (only by accident because NFA ignores trailing chars), whereas for `/(a|ab)$/` or `/(.*?)b/` on `"abxb"`, slicing to DFA's longest `end` (`4`) and running NFA from `start = 0` on the *original* `hay` (not sliced) returns `(0, 2)` — wait: if you slice `hay` to `hay[start..end]`, `/(ab|a)x/` on `"abx"` works, **but** `/a(.*)b/` vs `/a(.*?)b/` on `"axbxb"`: DFA returns `(0, 5)`, and running NFA *anchored at `start`* on the full `hay` returns `(0, 3)` — which disagrees with `end`, proving the DFA's `end` is useless; meanwhile slicing to `hay[start..end]` breaks any `$` inside the pattern (`end` becomes fake EOF) and any `^` / `lastIndex` offset math unless carefully rebased.
  3. **Even `start` from `find_latin1` is only guaranteed exact if the DFA starts from the earliest possible match position** — which *is* true for standard Thompson/DFA language recognition (earliest `start` where *some* match exists in the language equals the earliest `start` where ECMA-262 finds a match, **provided** the language of the capture-free NFA equals the language of the original pattern: no backreferences, no lookarounds, no word boundaries, and no non-ASCII bail mismatch).
  4. **Hidden bug in the existing `regexp_dfa.rs` plan:** The RFC claims `AsciiDfa::find_latin1` should use SIMD `memchr` on `self.req_byte` before `first_mask`, AND claims PostCSS/XML regexes exceed `56` ops / `64` states. Wait: `regexp_fast.rs:664–678` (`FastMatcher::RequiredByte`) **already runs `crate::simd::find_byte_simd` before `try_dfa_*` is ever reached** (`regexp_exec_fast.rs:215, 227, 254, 264`), and `regexp_dfa.rs` currently uses `u64` bitsets (`accept: u64`, `accept_eof: u64`, `eps_closure(u64)`) — raising `MAX_NFA_NODES`/`MAX_DFA_STATES` from `64` to `128` requires changing the entire subset-construction representation (`u128`) and adding byte-class compression (note: `LLP 0023 §2.1` doc text actually drifted from code — `LLP 0023` says `128` states / `32` classes, while `regexp_dfa.rs` on `HEAD` is still `64` states / flat `[u8; 128]`). Worse, the RFC cites `18%` / `20%` CPU on PostCSS and XML/CSV **without having inspected which actual regexes in PostCSS and `fast-xml-parser`/`papaparse` fail DFA eligibility** (e.g., if they use `\b`, backreferences, lookarounds, or UTF-16 strings, raising `64 -> 128` won't catch them at all!).
* **What to do instead:**
  1. **Never slice `hay` to `[start..end]` for capture extraction.** For capture-bearing patterns (`num_captures > 1`, no backrefs/lookarounds/word-boundaries), use the capture-free DFA strictly in two **sound** ways:
     - **Non-`/g`, non-`/y` `test()`:** exact boolean existence (`stop_on_first_accept = true`), zero NFA call.
     - **`exec()` / `/g` `test()` start-position locator:** use the DFA to find the exact earliest matching `start` (or `None` to reject in $O(N)$), then run the backtracking NFA **once, anchored strictly at `start`, on the full unsliced `hay`** (`try_at(input, start, ...)`). That is 100% sound under ECMA-262 (since `L(DFA) == L(NFA)` implies the minimal `start` with a valid match is identical, and `try_at` on the full `hay` preserves exact leftmost-first alternation, non-greedy quantifiers, `$`, and capture groups).
  2. Before writing Slice 1D code, dump the actual hot regexes from `css-linter-postcss` and `protocols-msgpack-xml-csv` in Phase 0 and record the exact rejection reason for each (op count, state count, `num_captures > 1`, `\b`, `/m`, lookaround, or C-to-Rust FFI call overhead). Notice that `css-linter-postcss`'s `RegExp.test` hotspot may be dominated by `RegExp.prototype.test` FFI dispatch or sticky `/y` tokenizer regexes rather than DFA state count!

---

#### 2. Direct Governance Contradiction With `rules/NOT-DOING.md` and `LLP 0019.002` — Without an Explicit Scope Trade
* **Where:** §1 (lines 15, 28–33), §3 Contract 1 R1/R2 (lines 89–90), §4 Phase 2 (lines 143–149), §5 Fork 5 (line 164), audited against `rules/NOT-DOING.md:19–30` and `llp/0019.002-local-http-server.rfc.md:27–28, 43–48`.
* **Why it is fundamental:**
  `rules/NOT-DOING.md` is explicitly binding (`rules/RULES.md:55–56`). Look at what `rules/NOT-DOING.md:25–30` literally says:
  > *Narrow follow-up trade, 2026-12-09, LLP 0019.002: added a loopback-default Web Fetch HTTP/1.1 listener `Ibex.serve` inside `crates/ibex-standalone`'s opt-in `+net` feature to unblock OAuth PKCE callbacks, Web-standard Streamable HTTP/SSE MCP endpoints, and in-process HTTP tests; **in exchange, any `node:http` server compatibility layer and the conditional `edge-api-hono` throughput server revisit from LLP 0019 §4 are taken permanently off the pre-1.0 doing-list.***

  And `LLP 0019.002 §1`:
  > *"It serves local CLI callbacks, MCP endpoints, and tests over HTTP/1.1 — not multi-thousand-RPS dynamic Node middleware."*

  LLP 0031 simultaneously claims in §1 that it respects `NOT-DOING.md` with no scope trade ("optimizes the already-approved surfaces") **while**:
  - Framing the entire RFC around *"beating Bun on real server, CLI, streaming, and database workloads"* (line 15),
  - Setting R1's target to *"parity or faster [than `Bun.serve`]"* at concurrency 32 / 10k keep-alive requests (line 89),
  - Planning Phase 2 to replace or re-architect the network reactor (up to a custom `io_uring`/`kqueue` + SIMD HTTP/1.1 parser!) to rival `Bun.serve` / `uWebSockets` (lines 147, 162),
  - Adding a Phase 3 "Cold Node API Compatibility Tail" porting Node/Deno polyfills across 6 Node modules (lines 150–152).

  Deleting the obvious accidental double-allocation bug in `Ibex.serve` (Slice 1C) is basic hygiene on an approved surface and needs no trade. Building a custom HTTP/1.1 server reactor to beat `Bun.serve` at concurrency 32 — and dedicating an entire RFC to "beating Bun on real server workloads" — **is** moving the throughput-server goal back off `NOT-DOING.md` without paying the required trade ("write one line naming what it unblocks, and take something off the doing-list in the same PR").
* **What to do instead:**
  Make an explicit choice before Phase 0:
  - **Either** narrow LLP 0031 honestly to **CLI / MCP / Coding-Harness / Exact3 Runtime Hygiene** (keep Slice 1A/1B/1C-bugfix/1D, measure `Ibex.serve` on MCP/SSE latency & RSS rather than concurrency-32 `Bun.serve` req/s races, and drop Phase 2B and Phase 3 from this RFC),
  - **Or** amend `rules/NOT-DOING.md` in the same PR naming what high-throughput `Ibex.serve` unblocks and explicitly removing something of comparable weight from the doing-list. Do not smuggle a throughput-server program under "optimizing an already-approved loopback callback surface."

---

#### 3. B5 (`with_bytes`) Misses the Actual Double-Copy in the JS Shims (`cli_extras.js` and `cli_fs_path.js`)
* **Where:** §2 B5 (lines 64–67), §3 R4/R5 (lines 92–93), §4 Slice 1A (lines 116–118), audited against `crates/ibex-standalone/js/cli_extras.js`, `crates/ibex-standalone/js/cli_fs_path.js`, `crates/ibex-standalone/js/cli_core.js`, and `crates/ibex-standalone/src/host/{crypto_ops,zlib_ops,fs_ops}.rs`.
* **Why it is fundamental:**
  The RFC diagnoses B5 solely as Rust's `extract_bytes()` calling `.to_vec()`, and expects migrating `fs_ops`, `crypto_ops`, and `zlib_ops` to `with_bytes` to eliminate the extra allocation + `memcpy`. Auditing the actual JS shims reveals that **JS is already copying every buffer 1–2 times before Rust is ever called**:
  1. **`cli_extras.js:8–10` (`toBuf`):** `Buffer.from(input)` (`cli_core.js:142–147`) **unconditionally allocates a brand-new `Buffer` and copies every byte** even when `input` is already a `Uint8Array` or `Buffer`!
     - `zlib.gzipSync(buf)` (`cli_extras.js:15`): calls `host.zlibOp(kind, toBuf(input))` → full JS copy before Rust!
     - `crypto.timingSafeEqual(a, b)` (`cli_extras.js:104–105`): calls `Buffer.from(a)` and `Buffer.from(b)` → copies *both* inputs in JS before Rust!
     - `crypto.createHash('sha256').update(buf).digest()` (`cli_extras.js:110–124`): **copies every chunk in `update()` via `Buffer.from(data)`, buffers all chunks in `this._chunks`, and then calls `Buffer.concat(this._chunks)` in `digest()`** (a second full copy + allocation even for single-chunk hashes, and catastrophic memory amplification for streaming multi-chunk hashes!). Same in `Hmac` (`cli_extras.js:126–145`), `pbkdf2Sync`, and `hkdfSync`.
  2. **`cli_fs_path.js:228, 237`:** `fs.writeFileSync(path, u8)` and `fs.appendFileSync(path, u8)` call `Buffer.from(data)` when `data` is a `Uint8Array`/`Buffer` — copying the entire 16 MiB buffer in JS before calling `host.fsWriteFile`!
  3. **Even `crypto_ops.rs` has no incremental Rust `Hasher` handle:** `OP_CRYPTO_HASH` is one-shot only (`Sha256::digest(&data)`). If a benchmark or app calls `hash.update(chunk)` in a loop, JS accumulates all chunks in RAM and `Buffer.concat`s them.
  4. **Duplicate zero-copy view machinery:** `crates/ibex-seam/src/views.rs` *already implements* battle-tested, borrow-checked `as_bytes(&Vm, Value) -> Option<&[u8]>` (handling `FLAG_TA_AUTO_LEN` resizable ArrayBuffers, detached checks, `StringSlice`, etc. — note `host/mod.rs:1014`'s `extract_bytes` currently ignores `FLAG_TA_AUTO_LEN`!). Re-implementing `with_bytes` ad-hoc in `host/mod.rs` risks duplicating subtle `ArrayBuffer`/`TypedArray` edge cases already solved in `ibex-seam/src/views.rs` (or `ibex-vm::typed_array`).
* **What to do instead:**
  1. Fix the JS shims (`cli_extras.js`, `cli_fs_path.js`) in the same slice to pass `TypedArray`/`ArrayBuffer` views directly to host ops without `Buffer.from(...)` copying, and add lightweight streaming Rust `Hash`/`Hmac` handles (or at least single-chunk passthrough without `Buffer.concat`) so `createHash().update().digest()` is genuinely zero-copy.
  2. Put the canonical `&Vm -> Option<&[u8]>` borrow helper in one place (either lift `as_bytes` / `as_latin1_bytes` into `ibex-vm::typed_array` / `ibex-vm::string` or reuse `ibex-seam::views` if binary-size neutral) instead of re-implementing `TypedArrayCell` layout inspection in `ibex-standalone` (which also reduces surface area coupled to cell layouts under Contract 2).

---

#### 4. Phase 2 Option 2A ("Co-locate Tokio `current_thread` `LocalSet` on the VM Thread") Breaks Existing `EventLoop` Architecture & Embedder Integration
* **Where:** §2 B2 (lines 48–51), §4 Phase 2 Option 2A (lines 146–148), §5 Fork 3 (line 162), audited against `crates/ibex-standalone/src/host/{event_loop.rs, mod.rs, net_ops.rs, ws_ops.rs, proc_ops.rs}`.
* **Why it is fundamental:**
  The RFC describes Option 2A as *"likely eliminates the cross-thread hop tax in ~300 LOC with zero new dependencies and `0 KiB` binary bloat"* by driving `rt.block_on` / `try_tick` inside `EventLoop`. Auditing `event_loop.rs` and `mod.rs` shows three concrete architectural collisions that make "~300 LOC drop-in co-location" false:
  1. **Blocking wait multiplexing (`std::sync::mpsc` vs Tokio reactor):** `EventLoop` is not only driven by Tokio — it receives `HostEvent::StdinChunk`, `ChildStdout`/`ChildStderr`/`ChildExit`, `Signal`, and **`HostEvent::Wake` from external embedder threads** (`CliHostHandle::event_sender()`, `pump_once(&mut vm, Some(wait))` used by `exact-tui-stub` per `LLP 0019.001`) over a `std::sync::mpsc::Receiver`. You cannot simultaneously park on `std::sync::mpsc::Receiver::recv_timeout` *and* Tokio's epoll/kqueue reactor without either polling (re-introducing latency/wakeups) or replacing `EventLoop`'s core `mpsc` with a Tokio-wakeable channel (`tokio::sync::mpsc` when `+net`, `std::sync::mpsc` when `-net`).
  2. **Re-entrancy & `&mut Vm` ownership:** In Tokio's `LocalSet`, `hyper`'s `service_fn` runs inside an `async` task polled by `rt.block_on(...)`. While `hyper` is inside `block_on`, the VM cannot be borrowed `&mut Vm` directly inside `service_fn` unless `service_fn` still queues requests into a local `RefCell<VecDeque<...>>` and returns `Poll::Pending` until `block_on` yields back to the JS driver loop! And `tokio::runtime::Runtime` has **no public `try_tick()` API** that parks cleanly until either a Tokio I/O readiness event OR an arbitrary non-Tokio wake fires; driving `LocalSet` via `rt.block_on(local.run_until(...))` requires turning the entire `run_until_idle` loop inside out (and breaks `pump_once` if not carefully structured around a future that yields immediately after one I/O readiness batch).
  3. **False B2 diagnosis about `wait_next()`'s `50 ms` timeout:** §2 B2 (line 51) claims *"Furthermore, `EventLoop::wait_next()` (`event_loop.rs:369`) defaults to a `50 ms` polling fallback timeout"*. Reading `event_loop.rs:368–383` shows `self.rx.recv_timeout(timeout)` **wakes immediately on `tx.send(...)`** — the `50 ms` is only an upper bound when completely idle with no timers and no events, NOT a polling latency added to active HTTP requests! That is a misdiagnosis in §2.
  4. **Multi-VM / `net_ops` static singleton coupling:** Today `NET_CMD_TX` (`net_ops.rs:237`) is a process-global `OnceLock` shared by `fetch()`, `ws_ops.rs`, and `http_server_ops.rs`. Moving Tokio onto the VM thread means `fetch()`, `WebSocket`, and `Ibex.serve` must ALL move to a thread-local runtime owned by `EventLoop` (and cleaned up on `EventLoop::reset()` / `Drop`), plus `ibex-standalone` must still link **0 bytes of Tokio** in `cli`/`crypto` profiles.
* **What to do instead:**
  1. Correct the B2 diagnosis (remove the false `50 ms` polling-latency claim).
  2. If Phase 1 receipts later justify Phase 2 (after an explicit `NOT-DOING.md` decision), design Option 2A honestly as a **unified `EventLoop` backend swap under `#[cfg(feature = "net")]`**: replace `EventLoop`'s `std::sync::mpsc` with `tokio::sync::mpsc::unbounded_channel`, run a thread-local `tokio::runtime::Runtime` (`current_thread`) + `LocalSet` whose `block_on` awaits `tokio::select!` over `(external_host_ev_rx.recv(), local_net_queue_notify.notified(), timer_sleep)`, and have `hyper`/`fetch`/`ws` tasks push events into a `Rc<RefCell<VecDeque<...>>>` on the same thread (zero locks, zero OS thread hops, works cleanly for both `run_until_idle` and `pump_once`, preserves `0 B` Tokio in `-net`).

---

#### 5. Slice 1C Lazy `Request` & "Trusted Immutable Headers" Has Subtle Web-Spec / Security Hazards + Unmentioned Cost Centers
* **Where:** §2 B1 (line 44), §4 Slice 1C (lines 127–133), audited against `crates/ibex-web-core/js/web_fetch_http.js`, `crates/ibex-web-core/js/web_fetch_data.js`, `crates/ibex-standalone/src/host/http_server_ops.rs:519–524, 907–931`.
* **Why it is fundamental:**
  Two assumptions in Slice 1C do not hold on close inspection of the code:
  1. **Hyper's wire header values are NOT guaranteed WHATWG-Fetch-normalized:** `http_server_ops.rs:520–524` extracts `req.headers()` via `v.to_str()`. `hyper`/`http::HeaderValue` permits leading/trailing OWS (`' '`, `'\t'`) or raw bytes in some edge cases, and `http::HeaderName::as_str()` is always lowercase — whereas WHATWG Fetch `normalize_header_value` (`ibex-web-data/src/headers.rs:42–55`) trims leading/trailing `\t \r \n` and rejects NUL/CR/LF. Calling `headersMakeTrustedImmutable` is only sound if `http_server_ops.rs` explicitly trims OWS (trivial in Rust in O(1) without allocating!) before passing pairs to JS, and `headersMakeTrustedImmutable` stays strictly private to `WEB_SLOT_FETCH` (never exposed to JS callers).
  2. **The `Response` side still pays heavy per-request JS/FFI overhead that Slice 1C ignores:** In `web_fetch_http.js:312–347`, every `new Response("ok")` or `Response.json({...})` allocates a `new Headers(initHeaders)` (`web_fetch_data.js:69–98`), calls `bridge.validateStatusText("")` via FFI (even for empty string `""`), calls `bridge.isNullBodyStatus(200)` via FFI, calls `extractBody("ok")` → `UTF8_ENC.encode("ok")` (allocates `ArrayBuffer` + `Uint8Array` + EPT entry + copies bytes), calls `this.#headers.has("content-type")` (**FFI `bridge.validateHeaderName("content-type")`!**) and `this.#headers.append("content-type", "text/plain;charset=UTF-8")` (**2 more FFI calls!**), and then `responseTakeForServer` calls `headersGetRawEntries` (allocates outer array + pair arrays) → `read_header_pairs` in Rust (allocates `Vec<(String, String)>`) → `build_hyper_response` re-parses `HeaderName::from_bytes` + `HeaderValue::from_str`!
     Look at that count: a trivial `() => new Response("ok")` makes **5+ Rust FFI validation calls and 8+ heap allocations just inside `Response` construction + extraction**, completely untouched by Slice 1C's plan! And `Request.prototype.signal` made lazy (`cli_http_server.js:137, 173`) must still preserve the exact `LLP 0019.002` disconnect behavior: if `ClientClosed` arrives *before* `req.signal` is accessed, then a later read of `req.signal.aborted` must return `true` (not a fresh non-aborted signal!).
  3. **Also check `http_server_ops.rs` line cap (`RULES.md`):** `http_server_ops.rs` is already **1,151 lines** (cap is 1,500 lines), `net_ops.rs` is **1,297 lines**, `regexp_js.rs` is **1,454 lines**, and `regexp_es2024.rs` is **1,420 lines**. Any non-trivial expansion in those files will hit `caps.mjs` unless factored cleanly.
* **What to do instead:**
  1. Keep Slice 1C's direct `make_server_request` + sentinel `Request` constructor + sync `fetch()` fast path, **plus** fix the `Response` hot path in `web_fetch_http.js`:
     - Fast-path `status === 200` and `statusText === ""` without FFI (`isNullBodyStatus`/`validateStatusText` are trivial checks in JS!),
     - Add a trusted internal `headersAppendTrusted(h, lowerKey, val)` for `Response`'s own default `"content-type"` (`"text/plain;charset=UTF-8"` / `"application/json"`),
     - In `http_server_ops.rs`, trim OWS on wire header values before handing to `headersMakeTrustedImmutable`, and track a boolean `aborted` flag in request state so a lazily-created `req.signal` materializes as *already aborted* if `ClientClosed` fired earlier.

---

### Explicit Answers to the Five Architectural Forks (§5)

1. **Fork 1 · Parallel-Safety Freeze vs. Co-Design:**
   - **Choice:** **Keep the hard freeze** on `VmState` / `dispatch_abi.h` / `CellHeader` / `SmallValue` / `Pic4` / GC barriers — **do not co-design speculative JIT host-call ABI metadata now.**
   - **Confidence:** **92%**
   - **Rationale:** `ibex-standalone` host ops live behind `ExternalNativeFn` (`fn(&mut Vm, Value, &[Value], u16) -> Result<Value, Value>`) and `RootScope`. As long as Contract 2 is honored (and `with_bytes` lives in `ibex-vm`/`ibex-seam` rather than poking raw cell offsets in `ibex-standalone`, and SQLite pre-shaped rows go through a clean helper in `ibex-vm::object` rather than duplicating `ObjectCell` raw memory writes inside `ibex-standalone`), upgrading hot host ops to a future JIT fast-call ABI is a mechanical wrapper change once the JIT's calling convention and safepoints actually exist. Designing `pure`/`no_gc` flags before the JIT exists violates `RULES.md` ("no speculative specs") and risks baking in the wrong contract.
   - *(Note on one tiny seam worth keeping clean now: expose a single safe `alloc_object_with_shape_slots(vm, proto, shape_id, inline_cap, &[Value])` helper in `ibex-vm::object` so `sqlite_ops.rs` and `fs_ops.rs` never hand-write `ObjectCell` headers or `SmallValue` slots outside `ibex-vm`/`ibex-seam`! That protects the freeze if `ObjectCell` or write barriers evolve during JIT work.)*

2. **Fork 2 · Phase 1 Slice Prioritization & Cuts:**
   - **Choice:** **Execute in order: Phase 0 (with real-app RegExp rejection audit) → Slice 1A (`with_bytes` + JS shim zero-copy fixes + native `Buffer` + streaming `Hash`/`Hmac`) → Slice 1B (SQLite cached stmt metadata + streaming pre-shaped rows via `ibex-vm` helper) → Slice 1C (fix `Ibex.serve` double-alloc + `Response` FFI elimination + sync `fetch` fast path) → Slice 1D (ONLY after Phase 0 regex-profile proves which rejections actually cause the 18%/20% PostCSS/XML-CSV CPU, and using start-only DFA + unsliced NFA, never `[start..end]` slicing).** Cut Phase 3 from this RFC (demand-driven cold polyfills don't belong in an acceleration RFC).
   - **Confidence:** **88%**
   - **Rationale:**
     - **1A** (once JS-side `Buffer.from` / `Buffer.concat` copies in `cli_extras.js` & `cli_fs_path.js` are included!) is the highest-ROI, lowest-risk, zero-soundness-trap slice — pure leaf speedups of 10×–100×.
     - **1B** is also high-ROI and clean: stick with `rusqlite::Connection::prepare_cached` keyed by a numeric `stmt_id -> { sql, col_atoms, shape_id, schema_cookie }` (zero self-referential `unsafe`!), stream directly out of `rows.next()` into pre-shaped `ObjectCell`s via an `ibex-vm` helper, and validate that `PRAGMA schema_version` (or column names check via `stmt.column_count()` / cached `stmt` column-name pointer check) invalidates cached shapes if `ALTER TABLE` runs.
     - **1C** is a clear bugfix (the double-alloc round-trip in `http_server_ops.rs` was purely accidental), and adding `Response` FFI elimination unlocks the actual win.
     - **1D** has the highest soundness/complexity trap (`u64 -> u128`, byte classes, `/m`, capture semantics) and currently rests on an unverified assumption about *why* PostCSS and XML/CSV spend 18–20% in RegExp. Gate it on Phase 0's per-pattern rejection dump.

3. **Fork 3 · Phase 2 Reactor Strategy (2A Co-located Tokio vs. 2B Custom `io_uring`/`kqueue` + SIMD HTTP):**
   - **Choice:** **Stop at 2A (properly designed unified `EventLoop` with thread-local Tokio `current_thread` + `LocalSet`, gated on Phase 1 measurements AND explicit governance check); REJECT 2B (`io_uring`/`kqueue` + custom HTTP/1.1 parser).**
   - **Confidence:** **94%**
   - **Rationale:** 2B directly violates `rules/NOT-DOING.md` (building a bespoke Bun/`uWebSockets`-class server runtime), explodes cross-platform maintenance & security surface (HTTP request smuggling, keep-alive/chunked framing bugs, Linux `io_uring` seccomp/container restrictions vs macOS `kqueue` vs Windows), and adds binary size to an embeddable VM whose core product is Exact3. Even if `Ibex.serve` throughput is explicitly promoted onto the doing-list, a properly integrated single-thread Tokio + `hyper` reactor (2A) already eliminates every cross-thread hop and mutex lock while keeping battle-tested RFC 9112 parsing, TLS/WebSocket/fetch sharing, and zero extra dependencies.

4. **Fork 4 · `RegExp` 2-Pass Capture DFA Soundness:**
   - **Choice:** **Reject `[start..end]` slice-NFA; use the capture-free DFA strictly as (a) an exact boolean `test()` fast path (non-`/g`, non-`/y`) and (b) a *start-position* locator followed by `try_at` of the backtracking NFA on the FULL unsliced input at `start`.**
   - **Confidence:** **97%**
   - **Rationale:** Slicing `hay` to `[start..end]` is provably unsound under ECMA-262 for `$`, non-greedy quantifiers, and non-prefix-free alternations whenever `end < hay.len()` or `exact_end == false`. By contrast, for any capture-bearing pattern whose capture-stripped language is exactly represented by the DFA (no backrefs, no lookarounds, no `\b`, ASCII-only or non-ASCII-bail), the earliest index `start` at which *any* match exists is mathematically identical to ECMA-262's match start, and invoking `try_at(input, start, ...)` on the full unsliced input guarantees 100% ECMA-262 fidelity for `end` and every capture group while turning $O(N)$ failed-prefix scanning into DFA speed.

5. **Fork 5 · Governance / `NOT-DOING.md` Alignment:**
   - **Choice:** **An explicit scope decision is required right now: Phase 0 + Slices 1A, 1B, 1C (bugfix), and 1D fit inside approved surfaces ONLY if the RFC drops the "beat `Bun.serve` at concurrency 32" throughput-server framing and drops Phase 2B / Phase 3. If rivaling `Bun.serve` throughput on R1 is actually a goal, `rules/NOT-DOING.md` MUST be amended with an explicit trade in the same PR.**
   - **Confidence:** **90%**
   - **Rationale:** `rules/NOT-DOING.md:25–30` and `LLP 0019.002 §1` explicitly took high-throughput HTTP serving permanently off the pre-1.0 doing-list as the *exact* price paid to land `Ibex.serve` for loopback OAuth/MCP/tests. Keeping R1 framed around beating `Bun.serve` (and keeping Phase 2B on the table) while claiming zero `NOT-DOING.md` impact breaks the repository's core trade discipline. Reframe R1/R2 around MCP/loopback/SSE latency, single-client overhead, and RSS (or pay a real trade in `NOT-DOING.md`).

---

### Summary of Required Revisions Before Coding (`REVISE`)
1. **Resolve the `NOT-DOING.md` contradiction:** Either drop the `Bun.serve` throughput-server goal / Phase 2B / Phase 3 and reframe around CLI, SQLite, MCP/SSE, and Exact3 RegExp hygiene, or execute a real `NOT-DOING.md` trade.
2. **Fix Slice 1D's 2-pass capture design & gate on Phase 0 regex profiling:** Replace `[start..end]` slicing with `test()`-only + start-position-locator + unsliced `try_at(start)`; dump actual PostCSS & XML/CSV rejected regexes before raising `AsciiDfa` from `u64` to `u128`.
3. **Expand Slice 1A to fix JS-layer buffer copies:** Eliminate `toBuf` / `Buffer.from` copies in `cli_extras.js` and `cli_fs_path.js`, fix `Hash`/`Hmac` chunk-accumulation + `Buffer.concat`, and centralize the `&Vm -> Option<&[u8]>` borrow helper instead of duplicating `TypedArrayCell` handling in `host/mod.rs`.
4. **Expand Slice 1C to cover `Response` construction FFI + lazy-`AbortSignal` pre-abort state + Rust OWS trimming**, and add a shared `ibex-vm::object` pre-shaped allocation helper for Slice 1B/R5 so `ibex-standalone` stays decoupled from `ObjectCell` layout under the parallel-safety freeze.
5. **Fix the B2 misdiagnosis (`50 ms` `wait_next` is idle timeout, not request polling latency)** and, if Phase 2A remains on the roadmap, specify how `EventLoop`'s `mpsc` + `pump_once` embedder API will integrate with a thread-local Tokio runtime without breaking `-net` builds.
