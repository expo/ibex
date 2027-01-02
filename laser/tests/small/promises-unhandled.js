// Ends with 1
// A promise that is rejected and that nobody waits for ends the program, but only once the queue is empty.
const L = (...x) => console.log(...x); setTimeout(() => L("never"), 1); setImmediate(() => L("never either")); 
const late = Promise.reject(new Error("late")); queueMicrotask(() => queueMicrotask(() => late.catch((e) => L("in time", e.message)))); const tick = Promise.reject(1); process.nextTick(() => { L("tick"); tick.catch((e) => L("in time too", e)); });
const inner = (async () => { throw new Error("async"); })(); (async () => { for (let i = 0; i < 20; i++) await i; try { await inner; } catch (e) { L("after 20 turns", e.message); } })();
Promise.all([Promise.reject(2), Promise.reject(3)]).catch((e) => L("all", e)); Promise.allSettled([Promise.reject(4)]).then((l) => L("settled", l[0].reason)); Promise.race([1, Promise.reject(5)]).then((x) => L("race", x)); Promise.any([Promise.reject(6), 7]).then((x) => L("any", x));
new Promise((yes, no) => { yes(1); no(8); throw 9; }).then((x) => L("settled once", x)); const { promise, reject } = Promise.withResolvers(); promise.catch((e) => L("with", e)); reject(10); reject(11);
const p = Promise.reject(new Error("this one")); p.then(() => L("no")); p.finally(() => L("finally")).catch(() => L("caught")); p.catch(() => L("caught too"));
let n = 0; queueMicrotask(function f() { if (++n < 50) queueMicrotask(f); else L("the queue is empty now"); });
