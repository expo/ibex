# Promises resolved with a Promise settle early

**Status:** Closed
**Resolution:** Resolving a promise with a promise queues a job that adopts it, as in Node.
**Systems:** ibex-vm
**Author:** Charlie Cheever
**Date:** 2026-12-24

A Promise resolved with a plain native Promise settles one microtask earlier
than the specification requires. Code that depends on the order of unrelated
Promise reactions can see a different order from Node.

```js
const log = [];
new Promise(r => r(Promise.resolve())).then(() => log.push("adopted"));
let p = Promise.resolve();
for (let i = 1; i < 5; i++) p = p.then(() => log.push(i));
setTimeout(() => console.log(log.join())); // Node: 1,2,adopted,3,4. Ibex: 1,adopted,2,3,4
```

Returning a Promise from a `then` handler or an async function also settles
early.

`resolve_promise` in `crates/ibex-vm/src/promise.rs` adds the reaction to the
inner promise at once when its `then` is unmodified. The specification queues a
job that calls `then`, which costs one more microtask.

LLP 0032 measured a separate adoption job for plain promises. A fix should
start from those results, because this path is common in async code.
