# The in operator misses properties behind a second proxy

**Status:** Open
**Systems:** VM
**Author:** Tomasz Sapeta
**Date:** 2026-12-25

`in` and `Reflect.has` on a proxy without a `has` trap do not find a property
when the target inherits it from another proxy.

```js
const inner = Object.create(new Proxy({ x: 1 }, {}));
console.log("x" in inner, "x" in new Proxy(inner, {})); // Node: true true. Ibex: true false
```

`proxy_has` in `crates/ibex-vm/src/proxy.rs` calls `has_prop_by_atom` on the
target. That function does not call the `has` trap of a proxy in the prototype
chain. `has_prop_result` does.
