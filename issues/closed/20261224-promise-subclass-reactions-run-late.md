# Promise subclass reactions run late

**Status:** Closed
**Resolution:** A reaction holds the capability, and the call of its function is the next job after the handler.
**Systems:** ibex-vm
**Author:** Charlie Cheever
**Date:** 2026-12-24

`then` and `catch` on a `Promise` subclass settle their result one microtask
later than the specification requires. `finally` settles two microtasks later.
Plain `Promise` is correct.

```js
class P extends Promise {}
const log = [];
P.resolve().then(() => {}).then(() => log.push("subclass"));
Promise.resolve().then(() => {}).then(() => log.push("plain"));
setTimeout(() => console.log(log.join())); // Node: subclass,plain. Ibex: plain,subclass
```

`builtin_promise_then_es2024` in `crates/ibex-vm/src/promise_es2024.rs` settles
an internal bridge promise first. The capability's `resolve` and `reject` are
reactions of that bridge, so they run in a second job. Each `then` that
`finally` makes on the subclass adds the same delay. For the same reason, a
handler that calls `enterWith` settles the subclass promise in the store of
the `then` call, not in the new one.

A reaction can only name a child promise today. To remove the delay, let it
hold a capability, and call `resolve` or `reject` in the job that runs the
handler.
