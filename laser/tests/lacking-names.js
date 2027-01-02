// Names that some objects of a kind lack, that are put together, that are symbols, and objects that have moved.
const S = Symbol("s"), T = Symbol("t");
function node(i) {
  const n = { type: "node" + i % 3, start: i };
  if (i % 2) n.left = i;
  if (i % 3 === 0) n.right = "r" + i;
  if (i % 5 === 0) n.extra = undefined;
  if (i % 7 === 0) n.list = [i];
  return n;
}
const keys = ["left", "right", "extra", "list", "type", "toString", "nothing", "start"];
function cut(k) { return ("<" + k + ">").slice(1, -1); }
function walk(n, ks) {
  let s = "";
  for (const k of ks) { const v = n[k]; s += v === undefined ? "-" : typeof v === "function" ? "f" : Array.isArray(v) ? v.length : v; s += k in n ? "+" : "."; }
  return s;
}
const out = [];
for (let round = 0; round < 3; round++) for (let i = 0; i < 40; i++) out.push(walk(node(i), i % 2 ? keys : keys.map(cut)));
console.log(out.slice(0, 45).join(" "), out.length);
// What the prototype gives changes while objects lack the name.
function read(n, k) { return n[k]; }
const a = node(2), b = node(1), c = node(3);
console.log(read(a, "left"), read(b, "left"), read(a, "right"), read(c, "right"));
Object.prototype.left = "from above"; Object.prototype[S] = "symbol from above";
console.log(read(a, "left"), read(b, "left"), read(node(4), cut("left")), read(node(5), "left"), read(a, S), read(b, T));
delete Object.prototype.left; delete Object.prototype[S];
console.log(read(a, "left"), read(b, "left"), read(a, S));
// Symbols on objects with names that are made up.
const LEN = Symbol("LEN");
function doc(i) { const d = { type: "fill", parts: [i] }; if (i % 2) d[LEN] = i; return d; }
let sum = 0, none = 0;
for (let i = 0; i < 200; i++) { const d = doc(i); sum += d[LEN] ?? 1000; if (d[T] === undefined) none++; if (d.type !== "fill" || d.missing !== undefined || typeof d.hasOwnProperty !== "function") none = -1e9; }
console.log(sum, none);
class P { constructor() { this.a = 1; } get [S]() { return "getter " + this.a; } }
class Q extends P { constructor() { super(); this.b = 2; } [T]() { return this.b; } }
const pq = [new P(), new Q(), new Q()];
for (let r = 0; r < 3; r++) for (const o of pq) console.log(o[S], typeof o[T], o[LEN], o[T] ? o[T]() : "none");
// An object that gets more and more names, behind the back of those that have it.
function options(o) { let t = 0; for (let i = 0; i < 3; i++) t += (o.width || 0) + (o.tab || 0) + (o["extra" + i] || 0) + (o.last === undefined ? 100 : o.last); return t; }
const opt = { width: 80, tab: 2 }, holder = { opt };
console.log(options(opt));
for (let i = 0; i < 12; i++) { opt["extra" + i] = i; console.log(options(holder.opt)); }
opt.last = 7; delete opt.tab; console.log(options(holder.opt), options(opt), holder.opt === opt);
Object.defineProperty(opt, "width", { get() { return 3; } }); console.log(options(holder.opt));
// Names that look like numbers.
const nums = { "1": "one", "01": "zero one", a: "a" }; for (const k of ["1", "01", cut("1"), cut("01"), cut("a"), 1]) console.log(nums[k]);
