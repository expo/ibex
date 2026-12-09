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

## Run the 5-Arm Headless Benchmark (`S1–S4`)

```bash
node bench/coding-harness/run-bench.mjs --save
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
