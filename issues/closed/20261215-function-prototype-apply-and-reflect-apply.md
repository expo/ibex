# Function.prototype.apply and Reflect.apply cost a different amount of fuel on the slow path

**Status:** Closed
**Resolution:** Main forwards spread calls to JavaScript closures through one charged frame; the example gives 299 ticks in the interpreter, AOT and stepped AOT for both calls.
**Systems:** VM, AOT
**Author:** Krzysztof Magiera
**Date:** 2026-12-15

When the target is a JavaScript closure, `ibex_try_fn_call_fast` charges one call tick. When it
declines, `apply_arg_count` in Rust charges one tick per argument instead. Both were like this
before #77. Array callbacks and other native targets are charged per argument on both paths.

```js
function m(a, b) { return this.n + a + b; }
function go(f, o, x) { return f.apply(o, x); }
let s = 0; const o = { n: 1 }, x = [1, 2];
for (let i = 0; i < 100; i++) s += go(m, o, x);
```

`--print-fuel` gives 300 in the interpreter, 299 in AOT and 350 in AOT with `--step-fuel 7`.
`Reflect.apply(f, o, x)` gives the same numbers. One rule has to win: charging per argument on both
paths also bounds the cost of building a long argument list.
