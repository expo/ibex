# Panel Review — LLP 0031 (Pass 1, Blind)

- **Seat:** Seat 5 (wt 5) — Grok (`grok -p ... -m grok-4.7 --effort xhigh --disallowed-tools "bash,edit,write"`)
- **Date:** 2026-12-11
- **Target:** `llp/0031-jit-orthogonal-runtime-acceleration.rfc.md`
- **Verbatim output:**

---

I'll audit LLP 0031 against the codebase only: read the RFC, then check its load-bearing claims in the rules and the host, fetch, and regexp sources.The RFC's bottlenecks and the NOT-DOING trade are the load-bearing claims. I'll check those against the host, fetch, and regexp sources next.**REVISE.** The copy and allocation costs in the HTTP request path, SQLite rows, `Buffer`, and `extract_bytes` are real. The program wrapped around them — Bun.serve parity, a co-located reactor, and a capture-window DFA — does not hold under `rules/NOT-DOING.md`, LLP 0019.002, or the regexp engine as written.

## 1. The scoreboard's pass condition is the throughput server LLP 0019.002 removed

R1 and R2 define success as closing the gap with `Bun.serve` (10k requests, concurrency 1 and 32, then parity or faster after a new reactor). Phase 2 exists only to win that comparison.

`rules/NOT-DOING.md` and LLP 0019.002 §1 already settled this. `Ibex.serve` was added as a loopback control plane for OAuth callbacks, MCP, and in-process tests. In the same trade, a general-purpose HTTP throughput server, including the `edge-api-hono` revisit, was taken off the pre-1.0 list. `rules/RULES.md` measures the product against Hermes boot and execution. Locating the code in `ibex-standalone` does not change that goal. Contract 1 makes the forbidden goal the gate for every later phase.

Keep a leaf program scored on the Hermes real-app suite and the CLI modules that are already approved. Treat any `Ibex.serve` change as an allocation cleanup of the local listener, checked by the existing `http_server` tests. A Bun.serve parity goal needs a new `NOT-DOING.md` trade that names what comes off the list, written before the scoreboard.

## 2. The capture-window DFA is unsound, and it is aimed at the wrong miss

`regexp_dfa.rs` already states the invariant: a capture-free DFA end equals the ECMA-262 leftmost-first end only when `exact_end` is true, and non-`/g`/`/y` `test()` is exact even when `exact_end` is false. Slice 1D compiles that DFA, takes its `(start, end)`, and runs the backtracking NFA only on `[start..end]`.

That window is a different match problem. Leftmost-first end depends on alternation order and greedy versus lazy quantifiers, so the language DFA's end is not group 0. `$`, lookahead, and longer attempts that fail all read past `end`. Backreferences change the language once `Save`s are erased. The builder rejects `num_captures > 1`, lookaround, and backreferences for this reason (`build_ascii_dfa` returns `None` at those patterns).

The 18% and 20% figures in LLP 0024 are time inside `RegExp.test` / `exec`, not a count of patterns over 56 ops or 64 states. In `bench/real-apps.mjs`, the harness regexes are `/^#[0-9a-fA-F]{6}$/` and `/var\((--[a-z0-9-]+)\)/i`. The first misses this DFA because `{6}` hits `min > 4`. The second misses because it has a capture. SIMD required-byte search is already on `FastMatcher` (`regexp_fast.rs`, `regexp_exec_fast.rs`). `AsciiDfa` has `first_mask` and no `req_byte`. NFA sets and the accept mask are `u64`s, so "raise the caps to 128" is a different automaton.

Extend the existing `test()` existence path to capture-erased patterns with no backreferences and no lookaround. For `exec`, use a DFA hit only as a start index and run the current NFA on the original string. Re-profile `css-linter-postcss` and `protocols-msgpack-xml-csv` and attribute misses to the actual reject (`min > 4`, captures, multiline) before touching the bitset.

## 3. Co-locating Tokio on the VM thread stalls the reactor LLP 0019.002 depends on

The net runtime is one background thread: `net_ops.rs` `thread::spawn`s a `current_thread` runtime and `block_on`s it. HTTP, `fetch`, and WebSocket all enter through `net_runtime_spawn`. The VM parks in `EventLoop::wait_next` on `mpsc::recv_timeout`. Streaming backpressure completes only because that thread can finish `reserve_owned` and post `ChunkAck` while the VM is parked or in JavaScript. LLP 0019.002 Q5 locked that split so the VM thread is never blocked on the server future.

The 50 ms value is the idle timeout when no timer is armed. A queued `HostEvent` wakes `recv_timeout` immediately. Option 2A, described as about 300 lines that call `block_on` or `try_tick` from `EventLoop`, stops polling the reactor for the whole time the VM is inside a handler or inside a wait that does not poll it. `reserve_owned`, fetch body pulls, and WebSocket reads then stall.

Leave the thread split in place. If a later measurement on an approved workload shows the hop dominating, replace `wait_next` with a park that polls this same runtime, in its own sub-RFC, covering fetch and WebSocket together.

## Forks

1. **Freeze.** Confidence **86**. There is no JIT calling convention to co-design with: `NOT-DOING.md` still defers a JIT, and LLP 0030 left it out of scope. Host ops should stay ordinary calls. Direct slot writes and EPT borrows should go through the heap helpers that already exist.

2. **Do 1A, a narrow 1B, and a narrow 1C. Limit 1D to the sound `test()` / start-index path.** Confidence **78**. `with_bytes` and native `Buffer` kernels match the code (`extract_bytes` always `to_vec`s, and `cli_core.js` walks bytes in JavaScript). For SQLite, `prepare_cached` is already called on every `run`/`get`/`all`; stream `Rows::next` into objects inside that borrow and reuse the column atoms and shape. Skip raw `sqlite3_stmt` handles. For HTTP, call `make_server_request` once from `handle_http_server_event` and delete the `onHttpRequest` → `httpSrvMakeRequest` → `make_server_request` round trip. That path really does allocate the headers and body twice.

3. **Neither 2A nor 2B.** Confidence **91**. 2B is the throughput server removed in LLP 0019.002. 2A, as specified, stalls the reactor that server uses.

4. **`test()` existence, plus a start index for `exec`.** Confidence **88**. A capture-free `(start, end)` followed by an NFA restricted to that slice is not leftmost-first once alternation, laziness, lookaround, or backreferences are in the pattern.

5. **Phase 0 and Phase 1 as written need a `NOT-DOING.md` trade now.** Confidence **93**. Approved surfaces are regexp in `ibex-vm`, the existing CLI modules, and `Ibex.serve` as a local listener. R1/R2 parity with `Bun.serve` is the goal the 0019.002 trade removed. I would refuse that trade while the product bar is Hermes.

The B1 round trip, the SQLite row buffer, the pure-JS `Buffer` loops, and the unconditional `extract_bytes` copy are worth doing on their own, inside those bounds.
