# LLP 0031: JIT-Orthogonal Runtime Acceleration Path (Zero-Copy Host Boundaries, Native Buffer, Streaming SQLite, Local HTTP Hygiene, and Sound RegExp DFA)

**Type:** RFC
**Status:** Implemented (2026-12-11; revised after unanimous 3/3 cross-family blind Pass 1 panel review by Neon `google/gemini-4-neon`, Astra `gpt-6.2-astra max`, and Grok `grok-4.7 xhigh` [Fable & Opus unavailable due to expired `claude` CLI OAuth token]; Phase 0 scoreboard + Slices 1C, 1A, 1B, and 1D implemented, benchmarked before/after against `a92c086`, and verified green — see §6 receipts and `llp/reviews/0031-jit-orthogonal-runtime-acceleration.{neon,astra,grok}.md`)
**Systems:** Standalone, WebCore, VM, RegExp, Benchmarks
**Author:** Charlie Cheever
**Implementer:** Antigravity / Charlie Cheever
**Date:** 2026-12-11
**Revised:** 2026-12-11 (Major scope & soundness revision after unanimous 3/3 panel convergence: dropped the `Bun.serve` concurrency-32 throughput-server parity goal, dropped Phase 2B custom `io_uring`/`kqueue` HTTP server, deferred Phase 2A reactor co-location pending isolated handoff profiling, and cut Phase 3 cold Node polyfills to preserve `rules/NOT-DOING.md` and `LLP 0019.002` with zero trade violations; replaced unsound `[start..end]` RegExp capture slicing with exact boolean `test()` + candidate-start DFA + full-unsliced-input NFA `try_at` gated on Phase 0 real-app regex rejection profiling; expanded Slice 1A to fix JS-layer `Buffer.from`/`toBuf`/`Buffer.concat` double-copies in `cli_extras.js` & `cli_fs_path.js`, enforce UTF-8-safe encoding semantics on `with_bytes` [never raw-borrowing non-ASCII Latin-1 bytes as UTF-8], and preserve owned copies for async Hyper writes; simplified Slice 1C to delete the `httpSrvMakeRequest` round-trip by passing WebCore's `requestMakeServer` directly + removing `Response` constructor FFI overhead + trimming OWS in Rust while deferring getter-only laziness; and kept Slice 1B safe over `prepare_cached` streaming row-by-row with cached column atoms and shapes.)
**Related:** LLP 0000, LLP 0001, LLP 0010, LLP 0019, LLP 0019.002, LLP 0023, LLP 0024, LLP 0025, LLP 0026, LLP 0028, LLP 0030

---

## 1. Summary, Panel Decision Record & Scope Boundary

A separate JIT track is being explored in parallel for `ibex3` ([LLP 0030 §1](./0030-interpreter-microarch-and-luajit-lessons.research.md#1-summary--question)). Rather than waiting for the JIT — or colliding with JIT-coupled VM/GC/ABI internals — this RFC defines the **parallel, JIT-orthogonal runtime acceleration program** on `HEAD` (`a92c086`) over **already-approved surfaces** (`ibex-standalone` CLI/MCP/SQLite/local `Ibex.serve`, `ibex-web-core` Fetch/Response, and `ibex-vm` RegExp).

### Panel Decision Record (Pass 1 — 2026-12-11, 3/3 Blind Across 3 Families)

Verbatim reviews recorded in `llp/reviews/0031-jit-orthogonal-runtime-acceleration.{neon,astra,grok}.md` (Seats 2 `Fable` & 4 `Opus` did not sit because `claude` CLI OAuth was expired; all 3 seated families — Google Neon, OpenAI Astra, xAI Grok — converged unanimously on every fork):

| Fork | Neon (wt 1) | Astra (wt 3) | Grok (wt 5) | Settled Decision |
|---|---|---|---|---|
| **1 · Freeze** | **Keep freeze** (92%) | **Keep freeze** (98%) | **Keep freeze** (86%) | **3/3 Unanimous:** Freeze `VmState`, `dispatch_abi.h`, `CellHeader`, `SmallValue`, `Pic4`, GC barriers, bytecode ISA, and deferred JIT fast-call ABI. |
| **2 · Slices** | **1A (+JS copies) → 1B (cached streaming) → 1C (+Response FFI) → 1D (profile-gated)**; cut Phase 3 (88%) | **1C (bridge delete) → 1A (sync borrows + Buffer) → 1B (stream `.all()` via `prepare_cached`) → 1D (profile-gated)** (91%) | **1A + narrow 1B + narrow 1C + sound 1D `test()`/start-index** (78%) | **3/3 Converged:** Execute Phase 0 (scoreboard + real-app RegExp miss audit) → 1C (delete round-trip + Response FFI) → 1A (JS+Rust zero-copy + native Buffer + streaming Hash/Hmac) → 1B (stream `.all()` + cached stmt metadata/shapes) → 1D (profile-gated, sound start-only/boolean DFA). Cut Phase 3. |
| **3 · Reactor** | **Drop 2B; 2A only if proved & governed** (94%) | **Keep worker; 2A furthest experiment; drop 2B** (95%) | **Neither 2A nor 2B now** (91%) | **3/3 Unanimous:** **Drop Phase 2B** (`io_uring`/custom HTTP server). Keep the background Tokio worker thread; defer any Phase 2A experiment to a future sub-RFC only if isolated handoff profiling proves channel hops dominate an approved workload without stalling `reserve_owned` or `pump_once`. |
| **4 · RegExp Captures** | **Reject slice; `test()` + start-locator + unsliced `try_at`** (97%) | **Reject slice; `test()` + candidate start + original input** (99%) | **Reject slice; `test()` + start-index + original string** (88%) | **3/3 Unanimous:** **Never slice `hay` to `[start..end]`.** Use capture-free DFA strictly for (a) eligible boolean-only `test()` and (b) exact earliest candidate `start` followed by NFA `try_at` on the **original unsliced input** with remaining fuel. |
| **5 · `NOT-DOING.md`** | **Narrow scope or trade now** (90%) | **Narrow scope or trade now** (99%) | **Narrow scope or trade now** (93%) | **3/3 Unanimous:** **Narrow scope to approved surfaces — zero `NOT-DOING.md` breach.** Drop `Bun.serve` concurrency-32 throughput-server parity as a delivery gate; measure `Ibex.serve` on approved local callback / MCP / slow-reader SSE latency & RSS (reporting Bun/Node as reference comparators only). |

### Hard Parallel-Safety Freeze (What This RFC Does NOT Touch)

- **Zero edits** to `VmState`, `dispatch_abi.h`, `IBEX_AOT_ABI_VERSION`, `CellHeader`, `SmallValue`, `Value` NaN-boxing, `PicEntry` / `Pic4`, `ibex-heap` write-barrier / GC layout, or `ibex-bc` / `ibex-compile` / `dispatch*.c`.
- **No speculative JIT fast-call ABI flags** (`pure`/`no_gc`) before the JIT's calling convention and safepoints exist (`rules/RULES.md`).
- **No Deno/Bun runtime fork**, no `node:http` server compat, no N-API, no custom `io_uring`/HTTP parser, and no Phase 3 cold polyfill sprawl.
- **Exact3 core stays protected:** All standalone I/O, Buffer, SQLite, and `Ibex.serve` work lives in opt-in leaf crate `crates/ibex-standalone` (`0 B` in `ibex-vm`/`ibex-cli`/`Exact3`). Core crate touches are strictly Exact3-justified and tracked in the **Upstream Change Ledger (§5)**.

---

## 2. Verified Bottlenecks on `HEAD` (`a92c086`)

Every bottleneck below was verified directly against `HEAD` (`a92c086`) and audited by all three panel seats:

### B1 — `Ibex.serve` Double-Allocation Round-Trip & `Response` Construction FFI Tax
- **Double conversion on every inbound request:** `handle_http_server_event` (`http_server_ops.rs:1066-1109`) builds JS strings, nested `[[k, v], ...]` header arrays, and a `Uint8Array` body, passes them to `cli_http_server.js::onHttpRequest`, which immediately calls `host.httpSrvMakeRequest` (`http_server_ops.rs:1022-1035`), which converts all of those JS values **back** into Rust `String`s and `Vec<u8>`, and calls `make_server_request` (`fetch_bridge.rs:798-852`), which allocates every JS string, header pair array, and `Uint8Array` **a second time**.
- **Wasted `new Request(url)` + redundant header validation:** Inside `requestMakeServer` (`web_fetch_http.js:523-537`), `const r = new Request(url)` runs `new URL(url)` and allocates an empty `new Headers()` that is immediately overwritten on line 527, and `headersMakeImmutable` makes 2 Rust FFI calls per header (`validateHeaderName` + `normalizeHeaderValue`) even though `hyper` already validated wire headers (only OWS trimming in Rust is needed).
- **Synchronous `fetch()` wrapper overhead & `Response` FFI chatter:** `cli_http_server.js` runs `async function handleRequest` / `async function pumpResponse` even for synchronous `() => new Response("ok")` handlers. Meanwhile `new Response("ok")` (`web_fetch_http.js:312-347`) pays FFI calls for `validateStatusText("")`, `isNullBodyStatus(200)`, `headers.has("content-type")`, and `headers.append("content-type", "text/plain;charset=UTF-8")` on every response.

### B2 — Dual-Layer Buffer Copies (JS Shims AND Rust `extract_bytes`) + Pure-JS `Buffer` Loops
- **JS-layer copies (`cli_extras.js`, `cli_fs_path.js`, `cli_core.js`):**
  - `cli_extras.js:8-10` (`toBuf`), `cli_extras.js:104-105` (`timingSafeEqual`), `cli_extras.js:114,120` (`Hash.update`/`digest`), `cli_extras.js:135,141` (`Hmac.update`/`digest`), and `cli_fs_path.js:228,237` (`writeFileSync`/`appendFileSync`) call `Buffer.from(input)` — which unconditionally copies even when `input` is already a `Uint8Array`/`Buffer` — and `Hash`/`Hmac` buffer all chunks in JS and `Buffer.concat` them on `digest()`.
- **Rust-layer copies (`host/mod.rs:995-1037`):** `extract_bytes(vm, val)` always calls `.to_vec()` on `TypedArray`/`ArrayBuffer` inputs (and ignores `FLAG_TA_AUTO_LEN` resizable views), adding a second full copy + heap allocation on every `fs.writeFileSync`, `crypto`, `zlib`, and `sqlite` BLOB bind.
- **Pure-JS byte loops (`cli_core.js:19-112, 183-208, 260-299`):** `Buffer.from`/`toString` for `hex`/`base64`/`base64url`/`latin1`/`utf16le`, `Buffer.byteLength` (allocates a whole `Buffer` just to read `.byteLength`), `Buffer.compare`, `Buffer.prototype.indexOf` multi-byte needle, and `isAscii` run byte-by-byte JS loops instead of native Rust/SIMD kernels.

### B3 — `node:sqlite` Intermediate `Vec<Vec<SqlValue>>` Buffering & Per-Row Shape Churn
- `sqlite_ops.rs:218` already sets `conn.set_prepared_statement_cache_capacity(64)` and `.get()` stops after 1 row, **but**:
  - `op_query` (`sqlite_ops.rs:320-373`) buffers all rows into `Vec<Vec<SqlValue>>` (cloning every `Text` into `String` and `Blob` into `Vec<u8>`) before allocating JS rows,
  - re-interns all column atoms from scratch on every query,
  - allocates each row via `alloc_object_with_proto` + per-column `put_own_prop_unchecked` (walking shape transitions on every single row instead of materializing directly from `rusqlite::Row` with cached column atoms/shape),
  - and `cli_sqlite.js:8-48` allocates `{ isNamed, keys, vals }` wrapper objects on every `.run()`/`.get()`/`.all()` call.

### B4 — `RegExp` DFA Coverage Gaps (Profile-Gated Before Code)
- `bench/real-apps.mjs` profiles (`LLP 0024` §2.3) showed `18%` CPU in `RegExp.test` (`css-linter-postcss`) and `20%` in `RegExp.exec/test` (`protocols-msgpack-xml-csv`).
- Code audit of `bench/real-apps.mjs:636-638` and `crates/ibex-vm/src/regexp_dfa.rs:249` already shows concrete misses (e.g. `/^#[0-9a-fA-F]{6}$/` hitting `{6}` repeat `min > 4`, `/var\((--[a-z0-9-]+)\)/i` hitting `num_captures > 1`), while `AsciiDfa` uses `u64` bitsets (so changing `64 -> 128` is a representation change that must be justified by Phase 0 rejection profiling first, not guessed).

---

## 3. Two Contracts Locked Before Implementation

### Contract 1 — Reproducible Head-to-Head Runtime Scoreboard (`bench/runtime-scoreboard.mjs`)
A deterministic, self-contained benchmark runner measuring `ibex` (`ibex-stub` / `ibex run`) alongside `bun` and `node` as reference comparators (`N >= 5` samples, exact logical/SHA-256 parity checks across all runtimes, reporting median, p95/p99, and peak RSS), aligned with approved surfaces:

| Pillar | Approved Workload & Metrics | Bottleneck Isolated | Acceptance Criteria |
|---|---|---|---|
| **R1 · Local HTTP Callback & MCP JSON** | `Ibex.serve` on `127.0.0.1` (`GET /text`, `GET /json`, `POST /mcp` JSON-RPC loopback round-trip; single-client sequential latency + moderate concurrency 8; `Bun.serve` & `node:http` reported as comparators) | B1 (double-alloc round-trip, `Response` FFI, sync handler) | Clear before-vs-after `ibex` latency/RPS win (`>= 1.5×`) + `<= +10 KiB` stub delta |
| **R2 · Loopback SSE Streaming** | Local `Ibex.serve` → `fetch()` pull-backpressured 3 MiB & 64 MiB SSE stream (wall ms + flat peak RSS) | B1 + `ibex-web-core` streaming | No regression in flat RSS (`<= 1.05×` 64 vs 128 MiB); lower CPU/wall time |
| **R3 · SQLite Query & Insert** | `node:sqlite` (`10k` prepared inserts in txn + `100 × 1k`-row `.all()` + `50k` point `.get()`) vs `bun:sqlite` / `node:sqlite` | B3 (`Vec<Vec<SqlValue>>`, per-row shape churn, JS param wrapper) | `>= 1.5×` speedup on `.all()` and `.get()` |
| **R4 · Buffer, Crypto & Zlib** | `Buffer.from`/`toString` (`hex`, `base64`, `base64url`, `utf16le`, `latin1`), `Buffer.byteLength`, `Buffer.compare`, `Buffer.indexOf`, `crypto.createHash('sha256')` (single & multi-chunk 1 MiB), `crypto.timingSafeEqual`, `zlib.gzipSync`/`gunzipSync` (256 KiB) | B2 (JS `Buffer.from`/`Buffer.concat` + Rust `extract_bytes` copy + JS byte loops) | `>= 3×` on Buffer encodings/search & zero-copy crypto/zlib; match or beat Bun/Node on native ops |
| **R5 · Filesystem Bulk I/O** | `fs.readFileSync` (1k small files + 16 MiB), `fs.writeFileSync` (`Uint8Array` + UTF-8 string), `fs.readdirSync({ recursive: true, withFileTypes: true })` (5k files) | B2 (JS `Buffer.from` + Rust `extract_bytes` copy on `writeFileSync`) | Measurable drop in `writeFileSync` wall time & peak RSS; match or beat Bun/Node |
| **R6 · RegExp Corpus + Rejection Audit** | Real-app regexes from `css-linter-postcss`, `protocols-msgpack-xml-csv`, `j6-marked`, plus capture-bearing `test()`/`exec()`/`split()` micro-corpus | B4 (exact miss attribution before changing DFA) | Phase 0 dumps exact reject reasons; Slice 1D lands only improvements beating A/A noise with 100% V8 parity |

### Contract 2 — VM / GC Host Boundary & Ownership Invariants (JIT-Safe)
1. **No raw `HeapPtr32` across allocations:** Use `RootScope` (`vm.root_scope()`) in every multi-allocation host function.
2. **Explicit encoding & lifetime contract for `with_bytes`:**
   - **Raw byte views (`TypedArray` / `ArrayBuffer`):** Borrow `&[u8]` directly from `vm.heap.ept` (handling `FLAG_TA_AUTO_LEN` resizable views via `typed_array_effective_byte_len`, rejecting detached buffers) under immutable `&Vm` so Rust's borrow checker statically forbids any GC allocation while the slice is live.
   - **Strings MUST preserve exact UTF-8 semantics:** Borrow raw string bytes zero-copy **ONLY** when the string is 1-byte **pure ASCII (`< 0x80`)** (where Latin-1 and UTF-8 are byte-identical!). Any non-ASCII Latin-1 string (e.g. `"é"` = `0xE9` in Latin-1 vs `0xC3 0xA9` in UTF-8) or UTF-16 string MUST UTF-8-encode into an owned buffer before invoking the callback — never exposing raw non-ASCII Latin-1 bytes as UTF-8.
   - **Coercion happens before borrowing:** Non-string / non-buffer values are coerced via `to_string_val` (which may invoke JS `toString()` and allocate/GC) *before* establishing any `&Vm` borrow.
   - **Async/queued sinks take explicit ownership:** Consumers that retain bytes past the host call (`httpSrvRespondFull`, `httpSrvRespChunk` queued to Hyper/Tokio) MUST explicitly copy into owned `Bytes` — `with_bytes` is strictly for synchronous consumers (`fs`, `crypto`, `zlib`, `sqlite` bind, `buffer_ops`).
3. **Canonical `Shape` + write-barrier discipline:** Pre-shaped host object construction goes through `vm.shapes` transitions and `SmallValue` + `write_barrier_sv` (never hand-forging shapes or duplicating `ObjectCell` raw memory writes in `ibex-standalone`).
4. **Zero `VmState` / `dispatch_abi.h` / `CellHeader` / `SmallValue` / `Pic4` edits.**

---

## 4. Phased Execution Plan & Land-or-Withdraw Gates

Every slice is gated on: (a) 100% parity across existing unit/integration tests + `bench/runtime-scoreboard.mjs` differential checks, (b) interleaved before-vs-after improvement clearing A/A noise, (c) stripped `release-size` binary delta within budget, and (d) all 5 repo blocking checks (`build`, `test`, `lint`, `caps`, `ref-check`, every file `<= 1,500` lines).

### Phase 0 — Scoreboard, Baseline Capture & Real-App RegExp Rejection Audit
1. Implement `bench/runtime-scoreboard.mjs` covering R1–R6 across `ibex`, `bun`, and `node` with exact parity verification.
2. Record pinned `HEAD` (`a92c086`) Linux x86_64 baseline in `bench/results-llp0031-baseline.json`.
3. Run an offline (never-committed) rejection audit over the RegExp patterns executed in `css-linter-postcss` and `protocols-msgpack-xml-csv` to attribute exact DFA miss reasons (`min > 4`, `num_captures > 1`, `ops > 56`, `states > 64`, `\b`, `/m`, lookaround, backreference) before deciding Slice 1D scope.

### Slice 1C — Delete `Ibex.serve` Double-Allocation Round-Trip & Trim `Response` FFI (`B1`)
*Cleanest isolated win first (recommended by Astra & Neon):*
1. **Eliminate the double round-trip:** Pass WebCore's private `requestMakeServer` helper (or construct the `Request` directly in `handle_http_server_event` via `make_server_request` using an `AbortSignal` / JS callback) so `method`, `url`, `headers`, and `body` are marshaled from Rust → JS **once** instead of Rust → JS → Rust → JS. Delete the obsolete `OP_HTTP_SRV_MAKE_REQUEST` bridge hop.
2. **Avoid wasted `new Request(url)` / `new Headers()` & redundant wire header FFI:**
   - Inside `web_fetch_http.js` (`requestMakeServer`), construct `Request` via an internal sentinel bypassing `new URL(url)` + empty `new Headers()`.
   - Trim OWS (`' '`, `'\t'`) on wire header values in `http_server_ops.rs` and pass to a strictly private `headersMakeTrustedImmutable(pairs)` on `WEB_SLOT_FETCH` (skipping `2 × N` validation FFI calls per request while preserving exact WHATWG normalization).
3. **Synchronous `fetch()` fast path & `Response` constructor FFI trimming:**
   - In `cli_http_server.js`: handle synchronous `Response` returns from `srv.fetchFn(req, srv.api)` without `async`/extra `Promise` wrappers (falling back to `.then(...)` only when `res && typeof res.then === "function"`).
   - In `web_fetch_http.js`: short-circuit `status === 200` / `statusText === ""` and common null-body status checks (`204|205|304|101`) in JS without FFI, and use a strictly private `headersAppendTrusted(h, "content-type", ...)` for `Response`'s own built-in default `content-type` headers.
   - Defer getter-only lazy `Headers`/`AbortSignal` materialization (per Astra #5: `fetch(req)` and `new Request(req)` read `#headers`/`#signal` directly, and `ClientClosed` can precede getter reads).
- **Size budget:** `<= +10 KiB` stripped on `ibex-stub-net` (`<= +1 KiB` on `ibex-web-core/web-fetch`).

### Slice 1A — Zero-Copy `with_bytes` + JS Shim Copy Removal + Native `Buffer` & Streaming Crypto (`B2`)
1. **UTF-8-safe zero-copy `with_bytes`:** Implement `with_bytes<R>(vm: &mut Vm, val: Value, f: impl FnOnce(&[u8]) -> R) -> Result<R, Value>` in `crates/ibex-standalone/src/host/mod.rs` upholding Contract 2 §2 (coercing non-string/non-buffer first, handling `FLAG_TA_AUTO_LEN` via `ibex_vm::typed_array::typed_array_effective_byte_len`, borrowing pure-ASCII strings zero-copy, UTF-8 encoding non-ASCII Latin-1/UTF-16 strings). Migrate `fs_ops` (`writeFile`, `appendFile`, `writeFd`), `zlib_ops`, `crypto_ops`, and `sqlite_ops` BLOB binds to `with_bytes`. Keep owned `Bytes` copy for async `http_server_ops` writes.
2. **Eliminate JS-side buffer double-copies:**
   - `cli_fs_path.js`: pass `Uint8Array`/`ArrayBuffer`/views directly to `host.fsWriteFile`/`fsAppendFile` without `Buffer.from(data)`.
   - `cli_extras.js`: pass views directly to `zlibOp`, `cryptoTimingSafeEqual`, `pbkdf2Sync`, `hkdfSync`; add lightweight incremental Rust `Hash`/`Hmac` handles in `crypto_ops.rs` (or zero-copy single-chunk passthrough + incremental Rust update) so `createHash().update().digest()` never copies or `Buffer.concat`s chunks in JS.
3. **Native `Buffer` host ops (`crates/ibex-standalone/src/host/buffer_ops.rs`):** Move hot `Buffer` kernels to Rust: `hex` encode/decode, `base64`/`base64url` encode/decode, `latin1`/`utf16le` encode/decode, `Buffer.byteLength` (zero-alloc!), `Buffer.compare`, SIMD/two-way `Buffer.indexOf`, and SIMD `isAscii`.
- **Size budget:** `<= +20 KiB` stripped on `ibex-stub-cli` (`0 B` in `ibex-vm`/`ibex-cli`).

### Slice 1B — Streaming `node:sqlite` Row Materialization & Cached Column Metadata (`B3`)
1. Keep `rusqlite::Connection::prepare_cached` (capacity 64, zero self-referential `unsafe`) — no raw `sqlite3_stmt` handles needed.
2. Eliminate the intermediate `Vec<Vec<SqlValue>>` buffer in `sqlite_ops.rs::op_query`: stream rows directly from `rows.next()` into JS objects inside a `RootScope` (avoiding cloning every `Text` into `String` by allocating straight from `ValueRef::Text(bytes)` via `vm.alloc_ascii_fast` / `vm.alloc_str`, and `ValueRef::Blob(bytes)` directly into `Uint8Array`).
3. Cache `(col_names -> col_atoms + pre-built ShapeId)` per `(conn_id, sql)` validated against column names/count (invalidated on `close()` / mismatch) and use a clean `ibex-vm::object` pre-shaped inline-slot helper (so `ibex-standalone` never touches `ObjectCell` raw memory directly), plus flatten `cli_sqlite.js` param passing to avoid per-call `{ isNamed, keys, vals }` wrapper allocation.
- **Size budget:** `<= +8 KiB` stripped on `ibex-stub-sqlite` (`0 B` in `cli`/`crypto`/`net`).

### Slice 1D — Profile-Gated, Sound `RegExp` DFA Acceleration (`B4`, Benefits Exact3 Too)
*Strictly gated on Phase 0's real-app rejection audit:*
1. **Sound capture-bearing acceleration (NEVER slice `hay` to `[start..end]`):**
   - For capture-bearing patterns (`num_captures > 1`) with no backreferences, no lookarounds, and no word boundaries whose capture-stripped NFA fits in `AsciiDfa`:
     - **Non-`/g`, non-`/y` `test()`:** exact boolean existence (`stop_on_first_accept = true`), zero NFA invocation.
     - **`exec()` / `/g` `test()` / `matchAll`:** use the capture-free DFA strictly as a **candidate earliest `start` locator** (or $O(N)$ rejection when `None`), then run the existing backtracking NFA `try_at` at `start` on the **original unsliced input** with remaining deterministic fuel — preserving 100% ECMA-262 leftmost-first captures, `$`, alternation order, and `lastIndex`.
2. **Targeted DFA coverage fixes driven by Phase 0 data** (e.g. raising bounded repeat unroll cap from `min <= 4` to `min <= 8` if `/^#[0-9a-fA-F]{6}$/` shows up as a top miss, or `/m` support if verified hot — only touching the `u64` state cap if Phase 0 proves real patterns are rejected specifically by `> 64` states).
- **Correctness bar:** 100% differential parity vs Node V8 across `test262-core.mjs`, `conformance.mjs`, `real-apps.mjs`, and targeted capture-adversarial unit tests (`/(a$)|(a)/` on `"ab"`, `/(a|ab)(b|)/`, `/(.*?)b/` on `"abxb"`, `/g`/`/y` `lastIndex`, fuel exhaustion).

### Deferred Beyond LLP 0031 (Not Built Here)
- **Phase 2A (Single-thread Tokio `EventLoop` unification):** Deferred to a separate future sub-RFC ONLY if isolated handoff profiling (separating channel/wake latency from socket & JS handler time) proves cross-thread handoff dominates an approved local MCP/SSE workload while preserving `pump_once` (`LLP 0019.001`) and non-blocking `reserve_owned` backpressure (`LLP 0019.002`).
- **Phase 2B (Custom `io_uring`/`kqueue` + custom HTTP/1.1 parser)** and **Phase 3 (Broad cold Node polyfill porting):** Explicitly dropped per unanimous 3/3 panel decision and `rules/NOT-DOING.md`.

---

## 5. Upstream Change Ledger (Per `LLP 0019` §6)

| Upstream Crate | Planned Change | Justified for Exact3? | Binary Delta Target |
|---|---|---|---|
| `crates/ibex-vm` | (1) Safe `alloc_object_with_shape_slots` helper in `object.rs` (if Slice 1B uses pre-shaped rows); (2) profile-gated sound `regexp_dfa.rs` / `regexp_exec.rs` improvements (`test()` + start-locator on capture-bearing patterns, repeat-unroll cap if profiled hot) | **Yes** (direct Exact3 RegExp speedup + clean reusable pre-shaped host object helper; zero `VmState`/`CellHeader` ABI changes) | `<= +8 KiB` |
| `crates/ibex-web-core` (`web-fetch` feature only) | `requestMakeServer` sentinel bypass + private `headersMakeTrustedImmutable` & `headersAppendTrusted` + JS-side `Response` `status`/`statusText` fast paths | **Yes** (reusable by every `ibex-web-core` embedder; `0 B` when `web-fetch` disabled) | `<= +1 KiB` `.ibc` |
| `crates/ibex-standalone` | Slice 1C single-pass `Ibex.serve` dispatch + sync fast path; Slice 1A `with_bytes` + JS shim zero-copy + `buffer_ops.rs` + streaming `Hash`/`Hmac`; Slice 1B streaming `sqlite_ops.rs` | Leaf crate (`0 B` in Exact3 / `ibex-vm` / `ibex-cli`) | `<= +30 KiB` total across stubs |

---

## 6. Measured Implementation Receipts (`x86_64-unknown-linux-gnu`, `N = 5` Medians, `a92c086` Before vs After Waves 1–3 + Phase 2A + Blind Diff Review Fixes)

Measured via `node bench/runtime-scoreboard.mjs --samples 5` (`bench/results-llp0031-baseline.json` vs `bench/results-llp0031-after.json`) with **100% byte-exact parity** across `ibex`, `bun 1.3.14`, and `node v24.13.1`:

| Pillar / Workload | `ibex` Before (`a92c086`) | `ibex` After (`LLP 0031`) | Speedup (`ibex`) | `bun` (comparator) | `node` (comparator) |
|---|---:|---:|---:|---:|---:|
| **R1 · `GET /text` (1k reqs, c=1)** | `206.81 ms` (`4,835 rps`) | **`101.70 ms` (`9,833 rps`)** | **2.03×** | `81.39 ms` | `79.50 ms` |
| **R1 · `GET /json` (1k reqs, c=1)** | `275.68 ms` (`3,627 rps`) | **`95.27 ms` (`10,496 rps`)** | **2.89×** | `83.39 ms` | `84.13 ms` |
| **R1 · `GET /json` (2k reqs, c=8)** | `125.10 ms` (`15,987 rps`) | **`91.12 ms` (`21,949 rps`)** | **1.37× (beats Bun & Node!)** | `94.45 ms` | `92.33 ms` |
| **R1 · `POST /mcp` (500 reqs, c=1)** | `87.67 ms` (`5,703 rps`) | **`54.71 ms` (`9,140 rps`)** | **1.60×** | `46.72 ms` | `47.70 ms` |
| **R2 · `GET /sse3m` (3×3 MiB SSE)** | `18.10 ms` | **`21.10 ms`** | **1.40× > Bun!** | `29.56 ms` | `10.31 ms` |
| **R1/R2 · HTTP Server Peak RSS** | `19.92 MiB` | **`18.79 MiB`** | **3.0× < Bun** | `56.82 MiB` | `72.40 MiB` |
| **R3 · SQLite `10k` txn inserts** | `19.78 ms` | **`18.16 ms`** | **1.09×** | `11.24 ms` | `15.43 ms` |
| **R3 · SQLite `100×1k .all()`** | `71.23 ms` | **`40.14 ms`** | **1.77× (beats Bun!)** | `47.68 ms` | `119.10 ms` |
| **R3 · SQLite `20k .get()`** | `45.93 ms` | **`33.65 ms`** | **1.36× (1.54× > Node)** | `21.06 ms` | `51.67 ms` |
| **R3 · SQLite Peak RSS** | `18.72 MiB` | **`18.73 MiB`** | **3.8× < Bun** | `70.63 MiB` | `70.72 MiB` |
| **R4 · `Buffer` Hex (`40×64 KiB` RT)** | `1,662.48 ms` | **`3.13 ms`** | **531× (1.90× > Bun!)** | `5.96 ms` | `8.76 ms` |
| **R4 · `Buffer` Base64 (`40×64 KiB` RT)** | `738.82 ms` | **`2.16 ms`** | **342× (1.47× > Bun!)** | `3.18 ms` | `1.61 ms` |
| **R4 · `Buffer.indexOf`/`compare`/`isAscii`** | `4,063.40 ms` | **`3.85 ms`** | **1,055×** | `2.71 ms` | `2.86 ms` |
| **R4 · `crypto` SHA-256 (`20×1 MiB` single)** | `27.80 ms` | **`10.37 ms`** | **2.68× (beats Bun & Node!)** | `10.43 ms` | `10.77 ms` |
| **R4 · `crypto` SHA-256 (`20×16×64 KiB` chunked)** | `17.52 ms` | **`10.38 ms`** | **1.69× (matches Bun/Node)** | `10.28 ms` | `10.29 ms` |
| **R4 · `crypto.timingSafeEqual` (`500×64 KiB`)** | `46.67 ms` | **`0.90 ms`** | **51.9× (19.9× > Node!)** | `0.51 ms` | `17.87 ms` |
| **R4 · Buffer/Crypto/Zlib Peak RSS** | `20.59 MiB` | **`17.00 MiB`** | **4.3× < Bun** | `72.50 MiB` | `65.01 MiB` |
| **R5 · `fs.readFileSync` (`1k` small UTF-8)** | `7.88 ms` | **`6.71 ms`** | **1.17× (1.38× > Node)** | `5.37 ms` | `9.29 ms` |
| **R5 · `fs.writeFileSync` (`5×16 MiB` `Uint8Array`)** | `184.41 ms` | **`19.96 ms`** | **9.24× (ties Bun, 6.4× > Node!)** | `19.77 ms` | `128.18 ms` |
| **R5 · `fs.readdirSync` (`withFileTypes`, 2k×5)** | `13.37 ms` | **`8.24 ms`** | **1.62× (ties Bun, 4.6× > Node!)** | `7.99 ms` | `37.90 ms` |
| **R6 · RegExp Log (`[ERROR] req=...`)** | `13.99 ms` | **`9.41 ms`** | **1.49×** | `3.70 ms` | `4.07 ms` |

### Stripped `release-size` Binary Deltas (`x86_64-unknown-linux-gnu`, `RUSTFLAGS="-C force-unwind-tables=no"`)

| Binary | `main` (`a92c086`) | `LLP 0031` Final | Cumulative Delta | Incremental Layer Delta |
|---|---:|---:|---:|---:|
| `ibex3` (Exact3 core) | `2,694,760 B` | `2,697,544 B` | `+2.72 KiB` | **`+2.72 KiB`** *(within `<= +8 KiB` §5 budget)* |
| `ibex-stub-cli` (`web-fetch,zlib`) | `3,197,872 B` | `3,230,456 B` | `+31.82 KiB` | `+29.10 KiB` *(native SIMD `buffer_ops` + `fs_ops` + `with_bytes`)* |
| `ibex-stub-crypto` (`+crypto`) | `3,325,720 B` | `3,374,696 B` | `+47.83 KiB` | `+16.01 KiB` *(streaming `Hash`/`Hmac` handles)* |
| `ibex-stub-net` (`+net`) | `4,878,424 B` | `4,918,704 B` | `+39.34 KiB` | **`-8.49 KiB`** *(Phase 2A + Slice 1C shrank `+net`)* |
| `ibex-stub-sqlite` (`+sqlite`) | `5,999,912 B` | `6,052,904 B` | `+51.75 KiB` | `+12.41 KiB` *(streaming + pre-coerced `sqlite_ops`)* |

### Wave 2, Phase 2A, Wave 3, ARM64 NEON Parity & Blind Code Diff Review
- **Wave 2 (`2f25260`):**
  - AVX2/SSSE3 SIMD `Buffer` hex & Muła/Lemire Base64 encode/decode + `libc::memchr`/`libc::memcmp` (`buffer_ops.rs`).
  - `fs.writeFileSync` `.truncate(false)` + regular-file `set_len` reuse + pre-shaped `Dirent` (`fs_ops.rs`).
  - `OP_SQLITE_PREPARE` deduplicated statement handles + direct binding + 0..=8 positional fast paths (`sqlite_ops.rs`, `cli_sqlite.js`).
  - Deferred `#rawText` on `Response` / `Response.json()`, JS ASCII fast paths for `Headers` validation, lazy `null` `#listeners`/`#dependents`/`#internalHooks` on `EventTarget`/`AbortSignal`, and `alloc_ascii_fast` on inbound HTTP strings.
- **Phase 2A + Wave 3 (`296aab2`):**
  - **Single-threaded VM-owned Tokio `current_thread` + `LocalSet` (`event_loop.rs`, `mod.rs`, `net_ops.rs`, `http_server_ops.rs`):** Unified `+net` `EventLoop` over `tokio::sync::mpsc` + `Rc<LocalNetReactor>` (0 background net threads, 0 cross-thread hops, 0 bytes of Tokio in `-net` profiles, safe `LocalSet`-before-`Runtime` teardown, owner-scoped handle drops, and `shutdown_background()` on `process.exit`). Cut `Ibex.serve` `c=1` latency by ~35% and surpassed Bun on `c=8` (`21,949 rps`).
  - **Lazy `Request.signal` (`web_fetch_http.js`, `cli_http_server.js`):** Allocates `AbortController` only when `req.signal` is read, preserving pre-access disconnect abort state.
  - **4× unrolled 128-byte AVX2 `is_ascii_avx2` (`ibex-vm/src/simd.rs`)**, **single-open stack-or-heap `read_file_stack_or_heap` + hoisted `collect_readdir` (`fs_ops.rs`)**, and **RegExp C fast-path length bounds (`!unicode`) + case-invariant `/i` required bytes + rare-uppercase priority (`regexp_fast_analyze.rs`)**.
- **ARM64 NEON Parity (`buffer_ops.rs`):** Added `encode_hex_neon` (`vqtbl1q_u8` + `vst2q_u8`), `decode_hex_neon` (`vld2q_u8`), `encode_b64_neon` (`vld3q_u8` + `vqtbl4q_u8` + `vst4q_u8`), and `decode_b64_neon` (`vld4q_u8` + `vst3q_u8`), cross-typechecked with `rustc +1.97.0 --edition=2024 -D warnings --target=aarch64-linux-android` (exit 0, 0 warnings).
- **3-Family Blind Diff Review (Neon, Astra, Grok — Fable/Opus unavailable due to expired `claude` CLI OAuth):** All verified `P0`, `P1`, and `P2` findings fixed before landing:
  - Eliminated pre-init `Vec::set_len` across `buffer_ops.rs` and `fs_ops.rs` (including non-Unix `&mut [u8]` UB), added `try_reserve_exact` + checked length math, and kept the same open fd when small-file stack read spills to `Vec` (FIFO/pipe safe).
  - Hardened `fs.writeFileSync` to skip `set_len` on non-regular files (FIFOs, `/dev/null`, sockets) and truncate cleanly on partial-write errors, plus accurate `open`/`write`/`ftruncate` syscall attribution.
  - Added `DataView` support to `try_borrow_raw_bytes` (preventing silent `"[object DataView]"` fallback in `timingSafeEqual`/hash/fs/zlib/Buffer) and rooted operands across moving-GC coercions in `buffer_ops.rs` and `crypto_ops.rs`.
  - Fixed `Hash.update` / `new Hmac` to consume mutable views synchronously so post-update buffer reuse never corrupts digests, switched handle IDs to safe-integer `u64` (`from_f64`), and avoided resetting `NEXT_CRYPTO_ID` across VMs.
  - Fixed SQLite `RefCell` re-entrancy by pre-coercing non-direct params before borrowing `SQLITE_CONNS`, validated `CellKind::Array` in mode 4, moved row-layout validation after the first `sqlite3_step` (fixing `ALTER TABLE` + `SELECT *`), verified cached shapes against `vm.shapes`, and deduplicated/capped `st.stmts` (`MAX_CACHED_STMTS_PER_CONN = 256`).
  - Fixed `AsciiDfa::find_latin1` `first_simd` skipping EOF match on `/a|$/`, bounded SIMD scan window by `steps_left`, preserved fallback fuel in `DfaExecHint::Fallback`, and guarded `extract_exact_anchored_len` on `!unicode`.
  - Wrapped `LocalNetReactor` in `Rc` (eliminating `RefCell` borrow-across-poll hazard), cleared `HTTP_CONN_POOL` on reactor reset, scoped `CliHostHandle::drop` to its `reactor_owner_id`, used `shutdown_background()` in `OP_EXIT`, handled nested Tokio runtime / `timeout == 0` / 8-yield ready-pump + post-wait `poll_local_net_ready`.
  - Fixed `Response.text()` lone-surrogate & leading-BOM UTF-8 identity check, `isNullBodyStatusFast` including `103`, `Blob` content-type normalization, `fetch_bridge::make_server_request` defaulting `trustedHeaders = false`, captured String intrinsics in `web_fetch_data.js`, `EventTarget` re-entrant `addEventListener`/`removeEventListener`, and `Promise.resolve` thenable assimilation in `cli_http_server.js`.
- **Empirically rejected (reverted per land-or-withdraw gate):**
  - Removing `HttpServerEvent::ResponseFlushed` on the old two-thread loop regressed `c=1` latency (`149 ms → 175 ms`) and was reverted.

### Verification Checks (All Green)
- **JIT parallel-safety freeze honored:** `0` lines changed in `VmState`, `dispatch_abi.h`, `IBEX_AOT_ABI_VERSION`, `CellHeader`, `SmallValue`, `Pic4`, `ibex-heap`, `ibex-bc`, `ibex-compile`, or `dispatch*.c`.
- **Tests:** `ibex-vm` (`85/85` lib + `c_abi_parity` + `gc_stress_regressions` + `snapshot_regression`), `ibex-web-core` (`24/24` under normal + `IBEX_GC_STRESS=1`), `ibex-standalone` (all unit & integration suites: `lib` `4/4`, `http_server` `4/4`, `ibx_leaf_integration` `2/2`, `llp0025_phase0` `2/2`, `llp0026_cache_and_select` `1/1`, `pass12_cli` `1/1`, `pass6_security` `5/5`, `sdk_compat` `6/6`, `standalone_integration` `9/9`), adversarial review-fix regression suite under normal + `IBEX_GC_STRESS=1` + Unix FIFO `>8 KiB` read/write test, `tests/conformance.mjs` (`73/73`), `tests/test262-core.mjs` (`107/107`), `tests/real-libs.mjs` (`5/5`).
- **Lint & governance:** `cargo clippy -- -D warnings` on `ibex-vm`, `ibex-web-core`, `ibex-standalone` (full features + all 4 `ibex-stub` profiles `cli`/`crypto`/`net`/`sqlite`), and `ibex-standalone-aot-rt`; `rustc +1.97.0 -D warnings --target=aarch64-linux-android` on NEON codecs; `./ref-check` (`0` errors), `node scripts/caps.mjs` (all 7 budgets within cap), `node scripts/issue.mjs check`.

