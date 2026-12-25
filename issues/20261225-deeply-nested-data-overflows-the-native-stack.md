# Deeply nested data overflows the native stack

**Status:** Open
**Systems:** VM
**Author:** Claude
**Date:** 2026-12-25

Recursion that calls back into script throws a `RangeError` before the native
stack runs out. These builtins recurse over a value without entering script,
so they never reach that check, and the process aborts.

```js
let p = {};
for (let i = 0; i < 200000; i++) p = new Proxy(p, {});
p.x;
```

With an 8 MiB stack on x86-64 Linux, these abort in a release `ibex3`:

- a chain of 200,000 proxies without traps: a property read, a call, and
  `Object.getPrototypeOf`
- `flat(Infinity)` on 200,000 nested arrays
- a regular expression with 20,000 nested lookaheads. Node aborts here too.

With 1 MiB, `String` of 200,000 nested arrays and a regular expression with
50,000 nested groups abort as well. With 8 MiB they throw.

`crate::native_stack::low` gives the answer to test in each recursion.
