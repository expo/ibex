// Very deep objects: they are cut, or shown to the end, or the stack is too small, but nothing breaks.
let o = {}; for (let i = 0; i < 300; i++) o = i % 3 ? { o } : i % 2 ? [o] : new Map([[i, o]]);
console.log(o); console.dir(o, { depth: 20 }); console.dir(o, { depth: null }); console.dir(o, { depth: 150, compact: false });
let p = []; for (let i = 0; i < 200000; i++) p = [p]; console.log(p); // with `depth: null`, Node says at another depth that it is too deep
let e = new Error("m"); e.stack = "Error: m"; for (let i = 0; i < 50; i++) { const f = new Error("m" + i, { cause: e }); f.stack = "Error: m" + i + "\n    at x (y.js:1:2)"; e = f; } console.log(e); console.dir(e, { depth: null });
let l = null; for (let i = 0; i < 1e5; i++) l = { v: i, l }; console.log(l); console.log("%s %o %O %j", l.l.l.v, { a: { b: { c: { d: { e: { f: 1 } } } } } }, { a: { b: { c: { d: { e: { f: 1 } } } } } }, { a: [] });
const custom = Symbol.for("nodejs.util.inspect.custom"); let n = 0; const S = { [custom](d, o, i) { n++; return i(this, o); } }; try { console.log(S); } catch (e) { console.log(e.name, e.message); } console.log(n > 300);
