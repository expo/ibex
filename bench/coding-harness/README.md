# `ibex3` Coding-Harness Benchmark & `.ibx.ts` DX Scorecard (`LLP 0025`)

Periodic headless macro-benchmark comparing `ibex3`'s hybrid stack (`ibex-standalone` Rust host + certified C11 `.ibx.ts` leaves + selective AOT TS + interpreted TS) against Bun AOT (`bun build --compile`), plus a soundness-partitioned `$0` `.ibx.ts` verifier/authoring DX scorecard.

See [`llp/0025-coding-harness-benchmark.rfc.md`](../../llp/0025-coding-harness-benchmark.rfc.md) for the full design and fairness contract.

## Prerequisites

Build the release `ibex3` artifacts once:

```bash
cargo build --release -p ibex-standalone --features net,sqlite --bin ibex --bin ibex-stub
cargo build --release -p ibex-standalone-aot-rt --features net,sqlite
cargo build --release -p ibex-compiler-cli --bin ibex3c
```

## What the Benchmark Exercises (`S1–S4`)

The shared coding-harness app (`core/`, `kernels/`, `shims/`) models a Claude-Code-scale headless coding agent:
- **Boot & Registry (`S1`)**: 16 tool specs with JSON Schema definitions (`tools_registry.ts`), `.gitignore` glob compiler + permission policy engine, Anthropic SSE JSON assembler (`anthropic_stream.ts`), streaming Markdown/TS/diff syntax highlighter + 120×40 ANSI terminal compositor (`markdown_tui.ts`), and 4 certified C11 `.ibx.ts` leaves (`scanSseFrames`, `hashLines`/`myersDiffLines`, `scoreFuzzyBatch`, `grepLiteralLines`/`diffTerminalGrid`).
- **Streaming LLM + TUI (`S2a`)**: 25,000 Anthropic SSE JSON deltas (~4.03 MiB wire: `text_delta` with Markdown + fenced TS/diff code blocks, `thinking_delta`, `content_block_start`/`input_json_delta`/`stop` with full JSON Schema validation, and 100 full 120×40 ANSI framebuffer diffs).
- **Sustained Streaming Backpressure (`S2b`)**: 64 MiB and 128 MiB plain + gzip HTTP responses with consumer throttling.
- **Full Agent Coding Turn (`S3`)**: 5,000-file (~75-line TS module) workspace scan with `.gitignore` filtering, 20 fuzzy queries, 1,000-file literal+regex content grep, 50 multi-hunk Myers unified diffs with schema validation & TUI diff render, 2×5 concurrent `/bin/echo` tool spawns + 25 live stdio JSON-RPC 2.0 MCP worker calls (`core/mcp_worker.mjs`), and a 300-turn SQLite WAL session (`PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;`) + in-memory context-window compaction + cold reopen.
- **10-Tab Fleet Density (`S4`)**: 40-turn warm idle tabs + active Anthropic SSE/Markdown/TUI streaming tabs measured by `phys_footprint` and RSS (`N=1` vs `N=10`).

## Run the 5-Arm Headless Benchmark (`S1–S4`)

```bash
node bench/coding-harness/run-bench.mjs --runs 5 --save
```

Useful flags:
- `--arms bun-aot-idiomatic,bun-aot-emitted,ibex-interp,ibex-leaves,ibex-hybrid-128`
- `--scenarios s1,s2a,s2b,s3,s4`
- `--s1-runs 10` (default 10 cold boots per arm)
- `--s4-ms 4500` (fleet streaming duration)
- `--save` (writes JSON baseline into `bench/coding-harness/history/`)

## Run the `$0` Soundness-Partitioned `.ibx.ts` DX Scorecard

```bash
node bench/coding-harness/dx-score.mjs --save
```

- `dx-corpus/valid-rejected/`: semantically sound `.ibx.ts` drafts tracking monotonic `% verified clean` and Farkas discharge rate.
- `dx-corpus/invalid-must-reject/`: defective `.ibx.ts` drafts **hard-gated at 0% verified clean** (any false accept fails with exit 1).
- `dx-heldout/`: 3 frozen unseen kernel specs (`utf8_json_scan`, `glob_match`, `varint_rle`) reserved for on-demand `N >= 10` paired A/B live-agent runs. Never mine held-out failures into `dx-corpus/`.
