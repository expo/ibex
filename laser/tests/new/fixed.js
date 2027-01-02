// Whether arrays and plain objects are frozen or sealed, after all that can happen to one; and copies of plain objects.
const out = [];
const f = (x) => [Object.isFrozen(x), Object.isSealed(x), Object.isExtensible(x)].map(Number).join("");
function kinds(r) {
  const a = [1, 2, r], b = ["x", , "z"], c = [], d = [{ n: r }], e = [1, 2, 3], g = [5, 6], h = [7, 8];
  const l = [f(a), f(b), f(c)];
  Object.freeze(a); Object.freeze(b); Object.freeze(c); Object.seal(d); Object.preventExtensions(e);
  l.push(f(a), f(b), f(c), f(d), f(e));
  g.name = "g"; Object.freeze(g); l.push(f(g));
  h.name = "h"; Object.seal(h); Object.defineProperty(h, "length", { writable: false }); l.push(f(h));
  const k = [1, 2]; Object.defineProperty(k, 1, { get() { return r; }, configurable: true }); Object.freeze(k); l.push(f(k), k[1]);
  const m = [1]; Object.defineProperty(m, "length", { writable: false }); Object.preventExtensions(m); l.push(f(m)); delete m[0]; l.push(f(m));
  const s = [1]; s[Symbol.for("q")] = 1; Object.preventExtensions(s); l.push(f(s)); Object.freeze(s); l.push(f(s));
  try { "use strict"; a[0] = 9; } catch (e) { l.push(e.name); }
  l.push(a.join(), b.length, c.length, d[0].n, h.join());
  return l.join(" ");
}
function copies(o, p) { const a = { ...o }, b = { ...o, x: 1 }, c = { x: 2, ...o }, d = { ...o, ...p }, e = { ...p, ...o, last: 3 }; a.more = 1; return [a, b, c, d, e].map(x => JSON.stringify(x)).join(); }
const big = {}; for (let i = 0; i < 40; i++) big["k" + i * 7 % 41] = i;
const gone = { a: 1, b: 2, c: 3 }; delete gone.b; gone.d = 4;
const hid = { a: 1 }; Object.defineProperty(hid, "secret", { value: 2 }); hid.z = 5;
const ro = Object.freeze({ a: 1, b: { c: 2 } });
const got = { get a() { return 5; }, b: 6 }, nums = { b: 1, 2: "two", 1: "one", a: 2 }, sym = { [Symbol.iterator]: 1, t: 2 };
class P { constructor() { this.x = 5; this.y = 6; } }
const loose = JSON.parse('{"q":1,"x":{"y":[1,2]},"r":null}');
for (let r = 0; r < 50; r++) {
  out.push(kinds(r));
  for (const o of [big, gone, hid, ro, got, nums, sym, new P(), loose, null, "str", [1, 2]]) out.push(copies(o, r % 2 ? loose : gone));
  const c = { ...ro }; c.a = r; c.n = 1; delete c.b; out.push(JSON.stringify(c), f(c), f(ro));
}
let t = 7; for (const s of out) for (let i = 0; i < s.length; i++) t = (t * 31 + s.charCodeAt(i)) % 1000003;
console.log(out.length, t); for (let i = 0; i < 17; i++) console.log(out[i]);
