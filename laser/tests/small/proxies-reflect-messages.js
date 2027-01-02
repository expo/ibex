"use strict";
// The functions of Reflect with arguments of every kind, and in which order they look at them.
const sym = Symbol("s"), log = [];
const show = (x) => typeof x === "string" ? JSON.stringify(x) : typeof x === "symbol" ? x.toString() : typeof x === "function" ? "fn" : Array.isArray(x) ? "[" + x.map(show).join() + "]" : x && typeof x === "object" ? "{" + Reflect.ownKeys(x).map((k) => String(k) + ":" + show(x[k])).join() + "}" : Object.is(x, -0) ? "-0" : typeof x === "bigint" ? x + "n" : String(x);
// The engine doesn't know what the source calls the function of a call, so what stands before “is not a function” is left out here.
const tell = (what, f) => { let r; try { r = show(f()); } catch (e) { r = e instanceof Error ? (e.name + ": " + e.message).replace(/^TypeError: .* is not a (function|constructor)$/, "TypeError: … is not a $1") : "threw " + show(e); } console.log(what + " -> " + r + (log.length ? " after " + log.splice(0).join() : "")); };
const key = (name) => ({ toString() { log.push("key " + name); return name; } }), bad = { toString() { log.push("bad key"); throw "bad"; } }, noisy = (o, n) => new Proxy(o, { get(t, k, r) { log.push(n + "." + String(k)); return Reflect.get(t, k, r); }, has(t, k) { log.push(n + "?" + String(k)); return k in t; } });
const values = [undefined, null, 1, "x", true, sym, 1n, {}, [], function f() {}, Object.create(null)];
//# part
for (const name of Reflect.ownKeys(Reflect).filter((k) => typeof k === "string").sort()) {
  const f = Reflect[name]; tell("Reflect." + name, () => [f.name, f.length, "prototype" in f]);
  for (const [i, x] of values.entries()) { tell(name + "(" + i + ")", () => typeof f(x)); tell(name + "({}, " + i + ")", () => typeof f({}, x)); tell(name + "(f, " + i + ", " + i + ")", () => typeof f(function () { return 1; }, x, x)); tell(name + "(f, [], " + i + ")", () => typeof f(function () { return 1; }, [], x)); }
  tell(name + "()", () => f()); tell(name + " with a bad key", () => f({}, bad)); tell(name + " of nothing with a bad key", () => f(1, bad)); tell("new " + name, () => new f({}, "a"));
}
tell("tag", () => [Object.prototype.toString.call(Reflect), Object.getPrototypeOf(Reflect) === Object.prototype, typeof Reflect]);
//# part
// a receiver of its own
const o = { get a() { return this; }, set a(x) { this.got = x; }, b: 1 };
for (const r of [1, "x", null, undefined, sym, {}, { b: 5 }, Object.freeze({ b: 5 }), Object.freeze({}), Object.defineProperty({}, "b", { get() {}, configurable: true }), Object.defineProperty({}, "b", { value: 3, configurable: true }), [1], new Proxy({}, {})]) {
  tell("get a", () => Reflect.get(o, "a", r) === r); tell("get b", () => Reflect.get(o, "b", r)); tell("set b", () => [Reflect.set(o, "b", 9, r), r, o.b]); tell("set c", () => [Reflect.set(o, "c", 9, r), r]); tell("set 0", () => [Reflect.set([1], 0, 9, r), r]);
}
tell("set a", () => { const r = {}; return [Reflect.set(o, "a", 3, r), r]; }); tell("set a on 1", () => Reflect.set(o, "a", 3, 1));
tell("set without a value", () => { const q = {}; return [Reflect.set(q, "x"), q]; }); tell("get without a name", () => Reflect.get({ undefined: 4 })); tell("has without a name", () => Reflect.has({ undefined: 4 }));
tell("set length", () => { const l = [1, 2, 3]; return [Reflect.set(l, "length", 1), l]; }); tell("set length", () => Reflect.set([1], "length", -1)); tell("set length", () => { const l = Object.freeze([1]); return Reflect.set(l, "length", 0); });
//# part
// apply and construct
const args = function (...a) { return a; };
for (const l of [[1, 2], [, 1], { length: 2 }, { length: 2, 0: 5 }, { length: "3", 1: 1 }, { length: -1 }, { length: NaN }, "ab", new String("ab"), new Uint8Array([1, 2]), (function () { return arguments; })(1, 2), function (a, b) {}, new Proxy([1, 2], {}), Object.create([7, 8])]) { tell("apply", () => Reflect.apply(args, null, l)); tell("construct", () => Reflect.construct(args, l)); }
tell("apply this", () => Reflect.apply(function () { return this; }, 5, [])); tell("apply no list", () => Reflect.apply(args, null)); tell("apply null", () => Reflect.apply(args, null, null));
tell("order", () => Reflect.apply(args, null, noisy([1, 2], "l"))); tell("order", () => Reflect.construct(args, noisy([1, 2], "l"))); tell("order", () => Reflect.construct(1, noisy([1], "l"))); tell("order", () => Reflect.construct(args, noisy([1], "l"), 1));
class B { constructor(x) { this.x = x; this.t = new.target === B; } } class C extends B { constructor(...a) { super(...a); this.c = 1; } }
tell("new.target", () => { const q = Reflect.construct(B, [1], C); return [q, q instanceof C]; }); tell("new.target", () => { const q = Reflect.construct(C, [1], B); return [q, q instanceof C]; }); tell("new.target", () => { const q = Reflect.construct(Array, [3], C); return [q.length, q instanceof C, Array.isArray(q)]; });
tell("new.target", () => { const F = function () {}; F.prototype = 1; return Object.getPrototypeOf(Reflect.construct(B, [], F)) === Object.prototype; }); tell("new.target", () => { const F = noisy(function () {}, "F"); return Reflect.construct(B, [], F); }); tell("bound", () => Reflect.construct(B.bind(null, 7), [8]));
tell("Date", () => Reflect.construct(Date, [0], Object).getTime);
//# part
// defineProperty: the name first, then the description, in its order
tell("define", () => Reflect.defineProperty({}, key("a"), noisy({ value: 1, writable: true, enumerable: 1, configurable: 0 }, "d"))); tell("define", () => Reflect.defineProperty({}, key("a"), noisy({ get() {}, value: 1 }, "d"))); tell("define", () => Reflect.defineProperty({}, bad, 1)); tell("define", () => Reflect.defineProperty({}, "a", { get: 1 })); tell("define", () => Reflect.defineProperty({}, "a", { set: {} }));
for (const t of [{}, { a: 1 }, Object.freeze({ a: 1 }), Object.freeze({}), [1], Object.freeze([1])]) for (const k of ["a", 0, "length", sym]) for (const d of [{}, { value: 1 }, { value: 2 }, { get: undefined }, { enumerable: false, configurable: false }]) { const u = Object.isFrozen(t) ? t : Array.isArray(t) ? [...t] : { ...t }; tell("define " + show(t) + " " + String(k) + " " + show(d), () => [Reflect.defineProperty(u, k, d), Reflect.getOwnPropertyDescriptor(u, k)]); }
tell("delete", () => [Reflect.deleteProperty({ a: 1 }, "a"), Reflect.deleteProperty(Object.freeze({ a: 1 }), "a"), Reflect.deleteProperty([1], "length"), Reflect.deleteProperty([1], key("0")), Reflect.deleteProperty({}, "none")]);
tell("proto", () => { const a = {}, b = Object.create(a); return [Reflect.setPrototypeOf(a, b), Reflect.setPrototypeOf(a, null), Reflect.setPrototypeOf(a, a), Reflect.getPrototypeOf(a), Reflect.setPrototypeOf(Object.freeze({}), null), Reflect.setPrototypeOf(Object.freeze({}), Object.prototype), Reflect.setPrototypeOf(Object.prototype, {}), Reflect.setPrototypeOf(Object.prototype, null)]; });
tell("a cycle that a trap runs into", () => Reflect.setPrototypeOf(new Proxy({}, { setPrototypeOf() { const a = {}; Object.setPrototypeOf(a, Object.create(a)); return true; } }), null)); tell("a cycle behind a proxy", () => { const a = {}; return Reflect.setPrototypeOf(new Proxy(a, {}), Object.create(a)); }); tell("a cycle behind a proxy", () => { const a = {}; Object.setPrototypeOf(new Proxy(a, {}), Object.create(a)); });
tell("keys", () => [Reflect.ownKeys({ b: 1, 2: 1, a: 1, 1: 1, [sym]: 1, "-1": 1 }), Reflect.ownKeys([1, , 2]), Reflect.ownKeys(function f(a) {}), Reflect.ownKeys(class { static x = 1; }), Reflect.ownKeys(new String("ab")), Reflect.ownKeys(new Uint8Array(2)), Reflect.ownKeys(/x/)]);
tell("extensible", () => { const q = {}; return [Reflect.isExtensible(q), Reflect.preventExtensions(q), Reflect.isExtensible(q), Reflect.preventExtensions(q)]; });
