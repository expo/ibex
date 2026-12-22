# ARM64 SSA misses sampled Call2 feedback and deopts every hit for a multiply leaf

**Status:** Closed
**Resolution:** LLP 0037.000 §18 normalizes the sampled PC, verifies the leaf frame and uses the ordinary native call on a miss. All 40,000 profiled wrappers completed with exact fuel and one alternate call.
**Systems:** AOT, Compiler, VM, ARM64
**Author:** Codex
**Date:** 2026-12-20
**Related:** LLP 0037.006 §3

The CLI profile and the C backend use the last byte of this call. SSA looks up
the next byte. Correcting that position alone exposes an unconditional exit in
the arm64 AOT closure guard. In the measured build the optimized body multiplies,
discards its result and resumes at the original call on every invocation.

## Reproduce

Save this as `pure.mjs` in a scratch directory. Use an arm64 AOT compiler and
matching runtime, with the `inspect` feature on the profiling CLI.

```js
function combine(x,y){return x*y}
function alt(x,y){return x+y}
function calc(f,x,y){return f(x,y)}
function run(n){let s=0;for(let i=0;i<n;i++){s+=calc(i===n-1?alt:combine,i,2)}return s}
console.log(run(40000))
```

```sh
ibex3c pure.mjs -o pure.ibc
ibex3 --pgo-feedback sample.pgo pure.ibc
ibex3c pure.mjs --aot=ssa --aot-select all --aot-feedback sample.pgo --aot-report-json -o sampled
sed 's/^call 7 4 5 /call 7 5 5 /' sample.pgo > next.pgo
ibex3c pure.mjs --aot=ssa --aot-select all --aot-feedback next.pgo --aot-report-json -o shifted
./sampled --print-fuel
./shifted --print-fuel
```

On the [measured build](../llp/0037.006-native-execution-architecture.research.md#3-how-much-would-perfect-information-buy)
the profiler wrote `call 7 4 5 2`. The last number is sampled and varies.
Check that the edge is present and verify function IDs if the compiler changed.
The last invocation selects a different function, which sampling missed.
Both binaries return 1,599,920,003 with 120,002 fuel. The sampled `calc`
body is 540 bytes and completes 40,000 calls natively. The shifted body
is 332 bytes and completes zero. Inspect `_ibex_ssa_fn_7` in the linked
image or use the AOT entry census to see the difference.

## What to verify

The [pure leaf path](../crates/ibex-ssa/src/build_inline.rs#L622-L653) lacks
the frame metadata needed by the [arm64 guard](../crates/ibex-ssa/src/arch/aarch64/aot_call.rs#L66-L83).
Recording the verified leaf's register count in an isolated build restored 39,997
native completions with the shifted profile. This test covers one signature.

Round-trip a real sampled edge while retaining the C and live feedback
conventions. Check both native completion and child invocation counts, guest
stack limits, exact fuel and one execution of the alternate target. Measure
miss cost too. Even with frame metadata, all misses cost 39% more elapsed
time than the generic control in the larger workload. See the
[research handoff](../llp/0037.006-native-execution-architecture.research.md#10-confidence-and-handoff).
