// A handler with getters: while one runs, nobody but the engine has the proxy, its handler, or what is being put into it. Everything is made in functions
// that are over by then, so that no register of the program holds it either.
// The collector frees whole lines of 128 bytes: what is to be missed needs dead neighbours, which `pad` makes.
const pad = () => { let n = 0; for (let i = 0; i < 4; i++) n += [i, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16].length; return n; };
const junk = () => { const l = []; [0, 1].forEach(() => { for (let i = 0; i < 30; i++) l.push([i], { i, s: "x" + i }, () => i, new Set([i]), { mark: "wrong", v: "wrong", a: "wrong" }); }); return l.length + 60; };     // a call from a built-in function is where the tests collect
const Lone = Proxy, alone = (f) => { pad(); const x = f(); pad(); return x; }, some = (v) => alone(() => ({ v: v + junk() }));
const lonely = (t, h) => alone(() => new Lone(t, h));
const own = (name, before, f) => { const h = alone(() => ({ mark: "mark" })); Object.defineProperty(h, name, alone(() => ({ configurable: true, get: alone(() => function () { before(); junk(); return f || function (...a) { junk(); return Reflect[name](...a); }; }) }))); return h; };
const say = (f) => { try { console.log(f()); } catch (e) { console.log(e.name + ": " + e.message); } };
// The proxy is a prototype, and its handler takes it out of there.
const above = (t, name) => { const o = {}; Object.setPrototypeOf(o, lonely(t, own(name, () => Object.setPrototypeOf(o, null)))); return o; };
{ const o = above({ a: "a" + junk() }, "get"); junk(); say(() => o.a); say(() => o.a); }
{ const o = above({ a: "a" + junk() }, "has"); junk(); say(() => "a" in o); say(() => "a" in o); }
{ const o = above({}, "set"); junk(); say(() => { o.a = "set" + junk(); return o.a; }); }
// The getter of a property is a proxy, and goes with it.
const got = () => { const o = {}; Object.defineProperty(o, "a", { configurable: true, get: lonely(function () { return "got " + this.b; }, own("apply", () => delete o.a)) }); return o; };
{ const o = got(); o.b = "b" + junk(); say(() => o.a); say(() => o.a); }
// What it is called on is only in the engine: a list turned into text calls the elements' methods on something that it has just read.
const lone = (name) => ({ get 0() { return { b: "lone" + junk(), get toString() { return lonely(function () { junk(); return this.b; }, own(name, junk)); } }; }, length: 1 });
say(() => Array.prototype.join.call(lone("apply"))); say(() => Array.prototype.join.call({ get 0() { return lonely({ b: "in" + junk(), toString() { junk(); return this.b; } }, own("get", junk)); }, length: 1 }));
// Taken away in the middle: the handler is asked to the end all the same.
const gone = (name) => { const r = Proxy.revocable({ a: 1 }, own(name, () => r.revoke(), function (t, ...a) { const m = this.mark; junk(); return name === "get" ? m + this.mark : name === "has" ? this.mark === "mark" : name === "ownKeys" ? ["a", this.mark] : name === "isExtensible" ? this.mark === "mark" : [this.mark].concat(m); })); return r.proxy; };
for (const name of ["get", "has", "ownKeys", "getPrototypeOf", "isExtensible"]) {
  const p = gone(name); junk(); say(() => name === "get" ? p.b : name === "has" ? "b" in p : name === "ownKeys" ? Object.getOwnPropertyNames(p).join() : name === "isExtensible" ? Object.isExtensible(p) : Object.getPrototypeOf(p).join()); say(() => p.b);
}
// Values that somebody has only just made
{ const to = {}, p = lonely(to, own("set", junk)); Object.assign(p, { get a() { return some("v"); }, get b() { return alone(() => ["w" + junk()]); } }); console.log(to.a.v, to.b[0]); }
{ const to = {}, p = lonely(to, own("defineProperty", junk)); Object.defineProperty(p, "a", { get get() { return alone(() => { const g = "g" + junk(); return () => g; }); }, configurable: true }); Object.defineProperty(p, "b", { get value() { return some("v"); } }); console.log(to.a, to.b.v); }
{ const made = [], L = function () { return lonely({}, own("defineProperty", junk, (t, k, q) => { junk(); made.push(q.value); return true; })); }; const set = (l) => { try { l(); } catch (e) { made.push({ v: e.name }); } };
  set(() => Array.from.call(L, [1, 2], (v) => some("f" + v))); set(() => Array.from.call(L, { length: 1, get 0() { return some("h"); } })); const A = [1, 2, 3]; A.constructor = { [Symbol.species]: L }; A.map((v) => some("m" + v)); A.flatMap((v) => [some("n" + v)]); junk(); console.log(made.map((q) => q.v).join()); }
{ const to = {}, p = lonely(to, own("setPrototypeOf", junk)); Reflect.setPrototypeOf(p, some("p")); console.log(to.v); Object.assign(p, { ["__proto__"]: 1, get ["__proto__"]() { return some("q"); } }); console.log(to.v); }
{ const P = lonely(function (a) { this.v = a.v; }, own("construct", junk)); console.log(new P(some("n")).v, Reflect.construct(P, [some("m")], lonely(function () { }, {})).v); }
{ const list = [1]; list.constructor = { get [Symbol.species]() { return lonely(function (n) { this.w = "w" + n; }, own("construct", junk)); } }; console.log(list.map((x) => x).w, list.concat([]).w); }
// List methods read something that is only just made, and put it somewhere else at once.
// The first thing to be put there is all that a getter has left of it.
{ const to = {}, p = lonely(to, own("set", junk)); let x = some("k"); const from = Object.defineProperty({}, "a", { enumerable: true, get() { const y = x; x = null; return y; } }); Object.assign(p, from); console.log(to.a.v); [1].forEach(() => { p.b = some("l"); }); console.log(to.b.v); }
const both = (n) => { const to = {}; return [to, new Proxy({}, { get get() { junk(); return (t, k) => k === "length" ? n : typeof k === "string" && +k >= 0 ? some("e" + k) : undefined; }, get set() { junk(); return (t, k, x) => { to[k] = x.v || x; return true; }; }, get has() { junk(); return () => true; }, get deleteProperty() { return () => true; }, get defineProperty() { junk(); return (t, k, d) => { to[k] = d.value.v; return true; }; } })]; };
for (const [name, ...a] of [["copyWithin", 0, 1], ["reverse"], ["shift"], ["unshift", 5], ["splice", 0, 1], ["sort", (x, y) => x.v < y.v ? 1 : -1], ["push", 1], ["pop"], ["fill", 7, 1]]) { const [to, p] = both(3); const r = Array.prototype[name].apply(p, a); console.log(name, JSON.stringify(to), r === p ? "itself" : JSON.stringify(r)); }
console.log("end");
