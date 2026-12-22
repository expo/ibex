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

A smaller control at `0f32e155` separates literal lowering from
the input length. Both forms print `false` on Apple arm64. With
`--fuel 10000000` both charge 16 units without a pause. With the
default grant the first charges zero and the second still charges 16.

```js
const s = "x".repeat(512);
print(/Z/.test(s));
```

```js
print(/Z/.test("x".repeat(512)));
```

The first emits `RegExpLitTest` (410). The second uses the constructor
and `CallThis1`. Even `print(/Z/.test("x"))` changes from zero to one
unit. See `target/bun-aot-0038.013/visitor/` for the disassembly and
matched runs. Finite grants of ten million, two million, 1,000,003
and 65,537 per step also agree on the three-output Prettier driver
with 0, 1, 3 and 53 pauses. Each costs 3,503,298 units compared with
3,472,537 unlimited. Resolve the difference in grant policy separately
from any difference between compilers.

Preserve bounded dispatch and observable effects. Compare against
the matcher’s exact charge on both hits and misses, including long
subjects, and decline when the cost cannot be derived. See LLP 0003
§2 on completed native trials. This observation concerns reporting
in unlimited mode. Additional variation with small grants needs
separate investigation.

Replayed the two 512-character examples and the one-character
literal as scripts after the §225 fix. On macOS arm64 and Linux
x86-64 they printed `false` and charged 16, 16 and 1 ticks respectively
in the interpreter and with empty and populated AOT tables. Unlimited,
ten-million-tick and stepped grants of one and three agreed in both
compiled binaries. The command-line interpreter checked the first
two grant modes.
