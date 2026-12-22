# Unlimited RegExp shortcuts omit matcher steps from reported fuel

**Status:** Closed
**Resolution:** Charge completed scans in the dispatcher, literal fallback and speculative worklist. The three probes now report 23, 23 and 78 ticks on both hosts (LLP 0037.000 §225).
**Systems:** VM, RegExp, Fuel, AOT
**Author:** Codex
**Date:** 2026-12-22

The standalone C11 runtime at `4dbeab1a` on Apple arm64 reports
different totals for the same completed computation even without a
single pause. Compile the following as `sample.mjs`.

```js
const r = /[xyz]/;
let result = 0;
for (let i = 0; i < 11; ++i) result += r.test("abc") ? 1 : 2;
console.log(result);
```

```sh
ibex3c sample.mjs --aot -o sample
./sample --print-fuel
./sample --print-fuel --fuel 100000000
./sample --print-fuel --step-fuel 100000000
```

All print 22. The totals are 13, 23 and 23, with zero pauses in the
last run. Writing `/[xyz]/.test("abc")` directly gives 12, 23 and 23.
With a saved expression and 200 nonmatching ASCII bytes the totals
are 18, 78 and 78. A fixed charge of one per shortcut would fail here.

On the 30-call Prettier handlers input, the default is 72,816,062.
Declining only `BID_REGEXP_TEST` in `dispatch_native_regexp.h` adds
674,909 units. Declining the C literal shortcut in `dispatch_coll.c`
alone can still leave an uncharged Rust path in `iter_ops_aux.rs`.
Metering those literal tests adds the remaining 1,920 units and
reproduces the finite total of 73,492,891. The data and diagnostic
relinks are in `target/bun-aot-0038.010/fuel/`. All runs match Node.

Preserve bounded dispatch and observable effects. Compare against
the matcher’s exact charge on both hits and misses, including long
subjects, and decline when the cost cannot be derived. See LLP 0003
§2 on completed native trials. This observation concerns reporting
in unlimited mode. Additional variation with small grants needs
separate investigation.
