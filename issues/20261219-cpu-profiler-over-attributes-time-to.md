# CPU profiler over-attributes time to built-ins

**Status:** Open
**Systems:** Inspect, Profiler
**Author:** Charlie Cheever
**Date:** 2026-12-19
**Related:** LLP 0032.009 §60

`ibex3 --cpu-profile` (the `inspect` feature, `crates/ibex-inspect/src/profiler.rs`) attributes
far more self time to native built-in frames than native sampling finds in the same runs.

On an M1 Max at `f70d0655`, interpreter profiles of the looped real applications from LLP
0032.009 §60.1 gave these built-in shares:
- `String.prototype.split` 52.7% and `String.prototype.replace` 21.4% of react-dom-ssr
- `JSON.stringify` 30.8%, `Set` 19.1% and `add` 18.8% of graphql-engine
- `Symbol` 20.6% of prettier-format-js
- built-ins 49% of all time across seven applications

macOS `sample` of the same bytecode on a symbolized build put `ibex_dispatch_enter` at about
75% of react-dom-ssr's leaf samples. `split` did not appear. C fast helpers plus Rust built-ins
were about 15% overall.

The likely cause is boundary accounting: time after a native call returns may be charged to
that native until the next flush. That is unconfirmed.

Reproduce: build `ibex-cli` with `--features jit,inspect`, then run
`ibex3 --cpu-profile out.cpuprofile app.ibc` on a looped real-app bundle. Sum self time by
node, then compare with `sample <pid> 3 1` on the same run without the profiler.

Until this is fixed, do not use `--cpu-profile` native shares to size built-in work, or as
`--aot-select` input.
