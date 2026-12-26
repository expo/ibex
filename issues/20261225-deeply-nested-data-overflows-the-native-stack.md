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

## Prototype cycles through a Proxy (2026-12-26)

A prototype chain may contain a cycle if a Proxy is part of it. Looking up a missing property on
such an object must throw a `RangeError`, as in Node. Ibex ends the process with a native stack
overflow, or never returns. A program can't catch either.

```js
const target = {}, proxy = new Proxy(target, {}), object = Object.create(proxy);
Object.setPrototypeOf(target, object);
try { object.x; } catch (e) { console.log(e.name); } // Node: RangeError
```

On macOS arm64 and Linux x64, `main` (c7681b5a) does this, and #311 does not change it:

| Operation on `object` | Ibex |
|---|---|
| `object.x`, `Reflect.get`, `object.x = 1`, `Reflect.set` with or without a receiver, a sloppy store, `__lookupGetter__` | aborts with a stack overflow |
| a store on an array or function with this prototype, `super.x`, `super.x = 1` | does not return |
| `"x" in object`, `object instanceof C`, `isPrototypeOf` | `false`, where Node throws |

The lookups that do not return need more than the stack check: a limit or a fuel charge that ends
in the same `RangeError`.
