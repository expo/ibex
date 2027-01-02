// return() of a generator that is in `yield*`: the inner `return`, a new function from a getter, is lost before it runs.
const inner = { [Symbol.iterator]() { return this; }, next() { return { done: false, value: 1 }; }, get return() { const z = { a: "kept" }; return () => { console.log(z.a); return {}; }; } };
const g = (function* () { yield* inner; })();
g.next(); g.return(5);
console.log("end");
