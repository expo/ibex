// Code that goes over values of any kind, as serializers do.
class Ext { constructor(t) { this.t = t; } }
class Sub extends Ext { constructor(t) { super(t); this.more = [t, t + 0.5]; } }
function Old(x) { this.x = x; }
const log = [];
function walk(v, d) {
  if (d > 9) return "deep";
  if (v === null) return "null";
  switch (typeof v) { case "number": return "n" + v; case "string": return "s" + v.length; case "boolean": return v ? "T" : "F"; case "undefined": return "u"; case "function": return "f"; case "symbol": return "y"; case "bigint": return "b" + v; }
  if (v instanceof Date) return "D" + v.getTime();
  if (v instanceof Sub) return "S" + walk(v.more, d + 1);
  if (v instanceof Ext) return "E" + v.t;
  if (v instanceof Old) return "O" + v.x;
  if (Array.isArray(v) || ArrayBuffer.isView(v)) { let s = "[" + v.length + ":"; for (const x of v) s += walk(x, d + 1) + ","; return s + "]"; }
  if (v instanceof Map) { let s = "M"; for (const [k, x] of v) s += walk(k, d + 1) + "=" + walk(x, d + 1) + ";"; return s; }
  if (v instanceof Set) { let s = "Z"; for (const x of v) s += walk(x, d + 1) + ";"; return s; }
  let s = "{"; const ks = Object.keys(v); ks.push("nothing"); for (const k of ks) s += k + ":" + walk(v[k], d + 1) + ",";
  let n = 0; for (const k in v) n += k.length;
  return s + n + "}";
}
const hole = [1, , 3], big = [1e10, 2 ** 31, -1, -0, NaN, Infinity], mixed = [1, "two", null, undefined, true, [4.5]];
function rec(i) { return { id: i, name: "n" + i, price: i * 1.25, ok: i % 2 === 0, dims: { w: i, h: i + 0.5 }, tags: ["a", "b" + i], nums: [i, i + 1], floats: [0.5, i / 3], ext: i % 3 ? new Ext(i) : new Sub(i) }; }
const all = [rec(1), rec(2), rec(3), hole, big, mixed, new Uint8Array([1, 2, 3]), new Float64Array([0.5, -0]), new Map([["k", 1], [2, { z: [] }]]), new Set([1, "x"]), new Date(5), new Old(7), new Sub(2), { b: 1, a: 2, 3: "three", [Symbol("q")]: 1 }, Object.create({ up: 1 }, { own: { value: 2, enumerable: true }, not: { value: 3 } }), "text", 5, -0.5, null, undefined, () => 1, 10n];
for (let r = 0; r < 4; r++) for (const v of all) log.push(walk(v, 0));
console.log(log.slice(0, all.length).join("\n")); console.log(log.length, log.slice(all.length, 2 * all.length).join() === log.slice(0, all.length).join());
// Arrays that change while something goes over them.
function over(a, f) { let s = ""; for (const x of a) { s += x + " "; f(a, x); } return s; }
console.log(over([1, 2, 3], (a, x) => { if (x === 2) a.push(9); }), over(["a", "b", "c"], (a, x) => { if (x === "a") a.length = 2; }), over([0.5, 1.5], (a, x) => { if (x === 0.5) a[1] = "text"; }), over([1, 2], (a, x) => { if (x === 1) a.name = "named"; }));
// What `instanceof` says once something has changed.
function kinds(v) { return [v instanceof Old, v instanceof Ext, v instanceof Date, v instanceof Object].map(Number).join(""); }
const o = new Old(1), e = new Ext(1), plain = {};
for (let i = 0; i < 3; i++) console.log(kinds(o), kinds(e), kinds(plain), kinds(5), kinds(null), kinds([]), kinds(Object.create(null)));
Old.prototype = { y: 1 }; console.log(kinds(o), kinds(new Old(2)));
Object.setPrototypeOf(e, Date.prototype); console.log(kinds(e), kinds(new Ext(3)));
Object.defineProperty(Ext, Symbol.hasInstance, { value: () => true }); console.log(kinds(plain), kinds(e), kinds(5));
// Object.keys after something has changed.
const r = rec(9); console.log(Object.keys(r).join()); delete r.name; r.late = 1; r[4] = "four"; console.log(Object.keys(r).join());
Object.defineProperty(r, "id", { enumerable: false }); console.log(Object.keys(r).join()); const k1 = Object.keys(rec(1)); k1.sort(); console.log(k1.join(), Object.keys(rec(1)).join());
const was = Object.keys; Object.keys = (v) => ["mine"]; console.log(walk({ mine: 1 }, 0)); Object.keys = was; console.log(walk({ mine: 1 }, 0));
