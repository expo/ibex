// `new` on what the analysis does not know: built-ins, plain functions, whatever a variable holds
const log = (...a) => console.log(...a.map((x) => typeof x === "string" ? x : JSON.stringify(x)));
function Point(x, y) { this.x = x; this.y = y; if (x === "other") return { other: y }; if (x === "throw") throw new RangeError("point " + y); }
Point.prototype.sum = function () { return this.x + this.y; };
class K { constructor(a) { this.a = a; this.t = new.target === K; } } class D extends Map { constructor(l) { super(l); this.extra = 1; } }
const make = (C, ...a) => { const r = a.length === 0 ? new C() : a.length === 1 ? new C(a[0]) : new C(a[0], a[1]); return r; };
const show = (x) => { log(Object.prototype.toString.call(x), x?.constructor?.name ?? "none", x instanceof Object); return x; };
for (let i = 0; i < 3; i++) {
  log(show(make(Map, [[1, 2]])).get(1), show(make(Set, [1, 1, 2])).size, show(make(Date, 0)).toISOString(), show(make(RegExp, "a+", "g")).flags, show(make(Error, "e")).message, show(make(Array, 3)).length, show(make(Array, 1, 2)), show(make(Point, 1, 2)).sum(), show(make(K, 7)).t, show(make(D, [[1, 1]])).extra, show(make(Uint8Array, 4)).length, show(make(Object)), make(Point, "other", 3), show(make(Point.bind(null, 5), 6)).sum(), show(make(WeakMap)).has({}));
  for (const [C, a] of [[Point, "throw"], [() => 1, 1], [5, 1], [Symbol, 1], [Math.max, 1], [Array, -1], [Map, 5], [undefined, 1], [{ f() {} }.f, 1]]) try { make(C, a, i); log("no error"); } catch (e) { log(e.constructor.name); }
}
const out = []; for (let i = 0; i < 400; i++) { const m = new Map([[i, { i }]]), p = new Point(i, new Set([i])); out.push([m, p, new Promise((r) => r(i))]); if (i % 50 === 0) out.push([new Map(), new Point(1, new Set()), Promise.resolve(1)]); } log(out.reduce((a, [m, p]) => a + m.size + p.y.size, 0), (await Promise.all(out.map((x) => x[2]))).reduce((a, b) => a + b, 0));
const P = Promise; class Q extends P { static get [Symbol.species]() { return P; } } const q = new Q((r) => r(3)); log(q instanceof Q, q.then((x) => x) instanceof Q, await q);
const settle = []; const wait = () => new Promise((r, no) => settle.push(r, no)); const all = [wait(), wait()]; settle[0](1); settle[3](new Error("second")); log(await all[0], await all[1].catch((e) => e.message));
let n = 0; const again = async (k) => { for (let i = 0; i < k; i++) { await new Promise((r) => { n++; r(); }); } return n; }; log(await again(500));
Point.prototype = { sum() { return "changed"; } }; log(new Point(1, 2).sum(), make(Point, 1, 2).sum());
