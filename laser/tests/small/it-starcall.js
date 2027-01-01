// it_sync and it_call in run.c: Symbol.iterator, return and throw that a getter has just made, while yield* calls them
const kept = []; const mk = () => { for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] }; return kept.length; };
const h = v => { const c = { deep: { v } }; return { get [Symbol.iterator]() { mk(); const k = [c]; return () => { mk(); mk(); let i = 0; return { next() { mk(); return { done: i > 2, value: k[0].deep.v + i++ }; } }; }; } }; };
for (let k = 0; k < 5; k++) console.log([...(function* () { yield* h("s" + k); })()].join());
const h2 = v => ({ [Symbol.iterator]() { return { next() { return { done: false, value: v }; }, get return() { const c = { v: { v } }; mk(); return x => { mk(); mk(); return { done: true, value: c.v.v + x }; }; }, get throw() { const c = { v: { v } }; mk(); return x => { mk(); mk(); return { done: true, value: c.v.v + x }; }; } }; } });
for (let k = 0; k < 5; k++) { const g = (function* () { const r = yield* h2("r" + k); return r + "!"; }); const a = g(); a.next(); console.log(a.return("x").value); const b = g(); b.next(); console.log(b.throw("y").value); }
