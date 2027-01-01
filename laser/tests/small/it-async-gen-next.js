// A sync generator's next() gets an async generator: a TypeError.
const g = (async function* () { yield 1; })(); Object.setPrototypeOf(g, (function* () { })());
try { for (const x of g) console.log("no error", x); } catch (e) { console.log(e.name); }
console.log("end");
