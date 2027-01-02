"use strict";
// Loops that put what one object has into another one.
function rest(o) { const x = {}; for (var k in o) k !== "ref" && (x[k] = o[k]); return x; }
function two(o) { const x = {}; for (const k in o) if (k !== "a" && "b" != k) { x[k] = o[k]; } return x; }
function all(o) { let x = {}; for (let k in o) x[k] = o[k]; return x; }
function more(o, p) { const x = {}; for (const k in o) x[k] = o[k]; for (const k in p) k !== "ref" && (x[k] = p[k]); return x; }
function kept(o) { const x = {}; let k; for (k in o) x[k] = o[k]; return [x, k]; }
function last(o) { const x = {}; for (var k in o) x[k] = o[k]; return k + "" + Object.keys(x).length; }
function into(x, o) { for (const k in o) x[k] = o[k]; return x; }
function self(o) { const x = o; for (const k in o) x[k] = o[k]; return x; }
class Point { constructor(a, b) { this.a = a; this.b = b; this.ref = 1; } get sum() { return this.a + this.b; } } class Deep extends Point { constructor() { super(1, 2); this.c = 3; } }
Deep.prototype.shown = "from above"; const S = Symbol("s"); let runs = 0;
const inputs = [
  { ref: 1, a: 1, b: "two", c: [3] }, { a: 1 }, {}, { ref: 5 }, new Point(3, 4), new Deep(), JSON.parse('{"x":1,"ref":2,"y":{"z":3},"a":null}'), JSON.parse('{"2":"b","1":"a","ref":0,"c":1}'),
  { get lazy() { runs++; return this.a; }, a: 9, ref: 0 }, { [S]: 1, a: 2, ref: 3 }, Object.defineProperty({ a: 1, ref: 2 }, "hidden", { value: 1 }), Object.create({ up: 1, a: 2 }, { own: { value: 3, enumerable: true } }), Object.create(null),
  JSON.parse('{"__proto__":{"bad":1},"a":1,"ref":2}'), [7, 8, 9], "text", null, undefined, 5, Object.freeze({ a: 1, b: 2, ref: 3 }), Object.fromEntries(Array.from({ length: 40 }, (_, i) => ["k" + i, i])), new Proxy({ a: 1, ref: 2 }, { get: (t, k) => (runs++, t[k] * 2) }),
];
const show = (x) => JSON.stringify(x) + (Object.getPrototypeOf(x) === Object.prototype ? "" : "!");
for (let r = 0; r < 30; r++) for (const i of inputs) { const l = [rest(i), two(i), all(i), more(i, inputs[r % 6]), kept(i)[0]].map(show).join(" "); if (r === 29) console.log(l, kept(i)[1], last(i), show(into({ q: 1, a: 0 }, i))); }
console.log(runs, show(self({ a: 1, b: 2 })));
{ const x = rest({ ref: 1, m: 1, n: 2 }); x.late = 3; delete x.m; console.log(show(x), Object.keys(rest(x)).join()); }
Object.defineProperty(Object.prototype, "a", { set(v) { runs += 1000; }, get() { return "got"; }, configurable: true }); console.log(show(all(inputs[1])), show(rest(inputs[0])), runs); delete Object.prototype.a;
Object.prototype.everywhere = 1; console.log(show(rest(inputs[0])), show(all(inputs[4]))); delete Object.prototype.everywhere; console.log(show(rest(inputs[0])));
const target = {}; Object.defineProperty(target, "a", { set(v) { runs++; } }); into(target, { a: 1, b: 2 }); console.log(show(target)); try { into(Object.preventExtensions({}), { a: 1 }); } catch (e) { console.log(e.name); }
