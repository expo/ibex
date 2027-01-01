// What is left of an object after some names are taken out of it, for every kind of object.
const show = o => Object.keys(o).join() + " " + JSON.stringify(o), rest = ({ a, ...r }) => r, rest2 = ({ a, b = 1, ...r }) => (r.n = b, r);
for (let i = 0; i < 20; i++) { rest({ a: 1, b: i, c: "x" + i }); rest2({ a: 1, b: i, d: null }) }
console.log(show(rest({ a: 1, b: 2, c: "x" })), show(rest({ a: 1 })), show(rest({ b: undefined, a: 1 })), show(rest2({ a: 1, d: 3 })), show(rest({ b: 1, 7: "seven", 3: "three", a: 0 })));
const { x, ...others } = { x: 1, y: [1, 2], z: { deep: true } }; others.z.deep = false; others.w = 5; console.log(x, show(others), others.hasOwnProperty("y"), "x" in others, others.toString === Object.prototype.toString);
class P { #h = 1; a = 1; b = 2; constructor(c) { this.c = c } get g() { return 5 } m() { return this.#h } } const p = rest(new P(3)); console.log(show(p), p instanceof P, p.g, p.m, Object.getPrototypeOf(p) === Object.prototype);
const dict = n => { const r = {}; for (let i = 0; i < n; i++) r["k" + i] = i; return r }, drop = (o, k) => { const { [k]: _, ...r } = o; return r }; for (let i = 0; i < 12; i++) drop(dict(i), "k" + i);
console.log(show(drop(dict(4), "k" + 2)), show(drop(dict(3), "no")), show(drop({ 1: "a", 2: "b", c: "d" }, 1)), show(drop({ 1: "a", 2: "b" }, "2")));
const s = Symbol("s"), withSym = drop({ [s]: 1, q: 2 }, "q"), noSym = drop({ [s]: 1, q: 2 }, s); console.log(withSym[s], show(withSym), noSym[s], show(noSym));
let calls = 0; const got = { get a() { calls++; return 1 }, get b() { calls++; return calls * 10 }, c: 3 }; console.log(show(rest(got)), calls, Object.getOwnPropertyDescriptor(rest(got), "b").get);
const hid = Object.defineProperty({ a: 1, b: 2 }, "c", { value: 3 }), up = Object.create({ inherited: 1 }, { own: { value: 2, enumerable: true, writable: false } }); const u = rest(up); u.own = 9; console.log(show(rest(hid)), show(u));
const t = f => { try { return show(f()) } catch (e) { return e.name } }; console.log(t(() => rest(null)), t(() => rest(undefined)), t(() => rest(5)), t(() => rest("ab")), t(() => rest([1, 2])), t(() => rest(() => 1)), t(() => rest(Object.freeze({ b: 1 }))));
const proto = rest(JSON.parse('{"__proto__": 1, "b": 2}')); console.log(Object.keys(proto).join(), Object.getPrototypeOf(proto) === Object.prototype);
const el = (tag, props) => { const { tone = "neutral", cls, kids, ...r } = props; return Object.assign({ tag, cls: "b-" + tone + (cls ? " " + cls : "") }, r) }; let n = 0;
for (let i = 0; i < 60; i++) { const e = el("span", i % 3 ? { tone: "t" + i, id: "i" + i, title: i } : { cls: "c", kids: [i], id: i }); n += JSON.stringify(e).length } console.log(n, JSON.stringify(el("b", { kids: 1, data: [1], on: true })));
