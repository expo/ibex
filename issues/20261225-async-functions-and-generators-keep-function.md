# Async functions and generators keep Function.prototype in their cell

**Status:** Open
**Systems:** VM
**Author:** Tomasz Sapeta
**Date:** 2026-12-25

The `proto` field of an async function or a generator holds `Function.prototype`.
Each reader must replace it with the real prototype. Some readers do not.

```js
const AsyncFunction = (async () => {}).constructor;
const isAsync = f => f instanceof AsyncFunction;
console.log(isAsync(async () => 1), isAsync(async () => 1)); // Node: true true. Ibex: true false
const f = Object.setPrototypeOf(async () => {}, Function.prototype);
console.log(f.constructor === Function); // Node: true. Ibex: false
```

- `ibex_rt_instanceof_fast` in `dispatch_fast_w21.c` and `aot_instanceof_direct` in
  `dispatch_aot_inline.h` read the field of the left operand. The slow path is correct, and
  it fills a cache that all sites share. Later tests use the cache and are wrong.
- After `Object.setPrototypeOf(f, Function.prototype)`, the field has the same value as
  before.

`bind` has a related defect: the bound function always inherits from `Function.prototype`,
not from the prototype of its target. `Object.getPrototypeOf((class extends Map {}).bind())`
must be `Map`.

If a new function had its real prototype in this field, no reader would have to replace it.
