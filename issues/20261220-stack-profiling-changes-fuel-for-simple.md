# Stack profiling changes fuel for simple export getters

**Status:** Open
**Systems:** VM, Inspect, Fuel
**Author:** Codex
**Date:** 2026-12-20

[LLP 0005.004 §2](../llp/0005.004-profiler-and-heap-snapshot.rfc.md#2-dual-mode-profiler-cratesibex-inspectsrcprofilerrs)
requires stack samples to preserve the fuel schedule. Attaching the
profiler can change whether a script completes. Save as `get.js`.

```js
function check() {
  let value = 1;
  const a = [4];
  const obj = {get cell(){return value;}, get item(){return a[0];}};
  value++;
  let sum = 0;
  for (let i = 0; i < 10; i++) {
    const pair = Object.values(obj);
    sum += pair[0] + pair[1];
  }
  return sum;
}
console.log(check());
```

```sh
cargo build --release -p ibex-cli --features inspect
cargo build --release -p ibex-compiler-cli
target/release/ibex3c --script get.js -o get.ibc
target/release/ibex3 --print-fuel --fuel 20 get.ibc
target/release/ibex3 --print-fuel --fuel 20 --fuel-profile get.folded get.ibc
target/release/ibex3 --print-fuel --fuel 20 --pgo-feedback get.pgo get.ibc
```

On arm64 macOS, ordinary execution fails with exit 3 at 20.
Each attached run prints 60 and spends 10. Remove the limit and
ordinary execution also prints 60 but spends 30. The two captured
getters compile to a cell read and a constant indexed read.
[The fast path](../crates/ibex-vm/src/getter_fast.rs) charges one
tick per read and declines when a stack profiler is present.
[The descriptor path](../crates/ibex-vm/src/descriptor.rs) then
invokes the closure through `call_value`. Account for entry exactly
once in both cases. Retain getter attribution, throws and exact pauses.

With `--features pgo-calls` instead, `--pgo-feedback` alone agrees with
ordinary execution. `--fuel-profile` still reproduces the discrepancy.
Keep this distinct from the [setter cache case](closed/20261220-prettier-fuel-changes-with-ssa-selection.md).
