# `yield*` over a sync iterable takes other turns than in Node

**Status:** Open
**Systems:** compiler
**Author:** Tomasz Sapeta
**Date:** 2026-12-25

In an async generator, `yield*` over a sync iterable gives the value of a pending promise one
turn too early. A rejection and a missing `throw` method also come one turn too early.

```js
const log = [];
const late = async v => { await 0; return v; };
async function* all(values) { yield* values; }
all([late("value")]).next().then(r => log.push(r.value));
(async () => { for (let i = 1; i < 6; i++) { await 0; log.push(i); } })();
setTimeout(() => console.log(log.join())); // Node: 1,2,3,value,4,5. Ibex: 1,2,value,3,4,5
```

If the value rejects and the iterator has a `return` method, `for await` calls it one turn too
late. `yield*` does the same if the promise was already rejected.

`emit_yield_star` in `crates/ibex-compile/src/async_gen.rs` awaits the result of the sync
iterator, and then awaits its value. `for await` calls `AwaitPromiseThen` with `(value, done)`
instead, which makes the promise that `%AsyncFromSyncIteratorPrototype%.next` returns, so its
values come in the correct turn.

Another difference is in `yield*` over any iterable: if a caller passes a rejected promise to
`return()`, the inner iterator does not get the rejection. The specification awaits the promise
first, and then calls `inner.throw` with the reason. Node 26.13.1 is no reference for this case,
because it calls `inner.next`.

```js
const inner = {
  [Symbol.asyncIterator]() { return this; },
  async next() { return { value: 1 }; },
  async throw(e) { return { value: "inner " + e }; },
};
async function* g() { try { yield* inner; } catch (e) { yield "outer " + e; } }
const it = g();
await it.next();
console.log((await it.return(Promise.reject(2))).value); // Specification: inner 2. Ibex: outer 2
```
