// Symbols on objects that are used as dictionaries: set, read, listed, copied, taken off, in JSON, frozen.
const A = Symbol.for("comments"), B = Symbol("printed"), C = Symbol.iterator, out = [];
const show = (o) => Object.keys(o).join() + "|" + Object.getOwnPropertySymbols(o).map(String).join() + "|" + Reflect.ownKeys(o).length + "|" + JSON.stringify(o);
function opts(n, r) { const o = {}; for (let i = 0; i < n; i++) o["k" + (i * 5 + r) % 23] = i % 3 ? i : "s" + i; return o; }
function attach(o, r) { o[A] = [r]; o[B] = new Set([r]); return o; }
function read(o, k) { return o[A][0] + o[B].size + (o[k] ?? "none"); }
function loop(o) { let s = ""; for (const k in o) s += k + o[k]; for (const [k, v] of Object.entries(o)) s += k + v; return s + Object.values(o).length; }
function copy(o) { const a = { ...o }, b = Object.assign({}, o), { k3, [A]: x, ...c } = o; a[A] = 5; return [show(a), show(b), show(c), k3, x?.length].join("~"); }
function gone(o) { const had = [A in o, B in o, C in o, Object.hasOwn(o, A), delete o[A], A in o, delete o[B], delete o[C]]; o[A] = 7; return had.map(Number).join("") + show(o) + String(o[A]); }
for (let r = 0; r < 60; r++) {
  const o = attach(opts(r % 14, r), r);
  out.push(read(o, "k" + r % 23), show(o), loop(o), copy(o));
  o["x" + r] = r; o[C] = function* () { yield* Object.keys(this); }; out.push([...o].length, show(o));
  const f = Object.freeze({ ...o }); out.push(Object.isFrozen(f), show(f)); try { f[A] = 1; } catch (e) { out.push(e.name); } out.push(f[A][0]);
  out.push(gone(o), show(o));
  const p = Object.create(o); p[B] = 1; p.own = 2; out.push(show(p), String(p[A]), p[B]);
  const n = { 5: "five", b: 1, 1: "one" }; n["z" + r] = 1; n[B] = r; n[r % 9] = "num"; out.push(show(n), copy(n));
  out.push(Object.getOwnPropertyDescriptor(n, B).value, n.propertyIsEnumerable(B), Object.entries(Object.getOwnPropertyDescriptors(n)).length);
  if (r > 50) { Object.defineProperty(o, B, { value: 3, enumerable: false }); out.push(show({ ...o }), show(o), o[B]); }
}
// Fast ways of arrays, Maps and Sets of one kind.
const nums = [3, 1, 2], half = [0.5, 1.5], text = ["a", "b"], set = new Set([1]), map = new Map([["a", 1]]);
function ways(a, i) { return a.at(i); }
function puts(m, s, k, v) { m.set(k, v); s.add(v); return m.size + s.size; }
for (let r = 0; r < 60; r++) for (const i of [0, -1, 1, 2, 5, -9, 0.7, -0.5, -1.5, 2.9, NaN]) out.push(ways(nums, i), ways(half, i), ways(text, i));
for (let r = 0; r < 60; r++) out.push(puts(map, set, "k" + r % 7, r % 11), map.get("k" + r % 7), set.has(r % 13));
out.push(puts(map, set, "obj", "text"), puts(map, set, 5, 1.5), [...map].join(), [...set].join());
let t = 7; for (const x of out) { const s = String(x); for (let i = 0; i < s.length; i++) t = (t * 31 + s.charCodeAt(i)) % 1000003; }
console.log(out.length, t); for (let i = 0; i < 40; i++) console.log(String(out[i * 13 % 900]).slice(0, 400));
