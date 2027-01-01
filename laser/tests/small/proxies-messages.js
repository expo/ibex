"use strict";
// Every rule that a trap can break, every kind of wrong trap, and what is said about it.
const sym = Symbol("s"), none = Symbol(), out = [];
const show = (x) => typeof x === "string" ? JSON.stringify(x) : typeof x === "symbol" ? x.toString() : typeof x === "function" ? "fn" : Array.isArray(x) ? "[" + x.map(show).join() + "]" : x && typeof x === "object" ? "{" + Reflect.ownKeys(x).map((k) => String(k) + ":" + show(x[k])).join() + "}" : Object.is(x, -0) ? "-0" : String(x);
// The engine doesn't know what the source calls the function of a call, so what stands before “is not a function” is left out here.
const tell = (what, f) => { let r; try { r = show(f()); } catch (e) { r = e instanceof Error ? (e.name + ": " + e.message).replace(/^TypeError: .* is not a (function|constructor)$/, "TypeError: … is not a $1") : "threw " + show(e); } console.log(what + " -> " + r); };
const fixed = (x) => Object.defineProperty({}, "a", { value: x }), setless = Object.defineProperty({}, "a", { get() { return 1; } }), getless = Object.defineProperty({}, "a", { set(x) {} });
const closed = Object.preventExtensions({ a: 1 }), P = (t, h) => new Proxy(t, h);
//# part
// get
for (const [x, y] of [[1, 2], ["x", "y"], [null, undefined], [{}, {}], [[1], [1]], [sym, none], [1n, 2n], [0, -0], [NaN, NaN], [NaN, 1], ["a'b", "long ".repeat(30)], [true, false], [1.5, "1.5"], [1n, 1n]]) tell("get fixed", () => P(fixed(x), { get: () => y }).a);
for (const y of [undefined, 1, {}, "x", null, sym]) tell("get without a getter", () => P(getless, { get: () => y }).a);
tell("get with a getter", () => P(setless, { get: () => 7 }).a);
for (const k of ["a", 5, sym, none, "", "ä€", "x y", -1, 1.5, 4294967295, 4294967294]) {
  const t = Object.defineProperty({}, k, { value: 1 }), f = Object.freeze({ [k]: 1 });
  tell("get " + String(k), () => P(t, { get: () => 2 })[k]);
  tell("set " + String(k), () => { P(t, { set: () => true })[k] = 2; });
  tell("set refused " + String(k), () => { P({}, { set: () => false })[k] = 2; });
  tell("has " + String(k), () => k in P(t, { has: () => false }));
  tell("has closed " + String(k), () => k in P(Object.preventExtensions({ [k]: 1 }), { has: () => false }));
  tell("delete " + String(k), () => delete P(t, { deleteProperty: () => true })[k]);
  tell("delete closed " + String(k), () => delete P(Object.preventExtensions({ [k]: 1 }), { deleteProperty: () => true })[k]);
  tell("delete refused " + String(k), () => delete P({}, { deleteProperty: () => false })[k]);
  tell("desc " + String(k), () => Object.getOwnPropertyDescriptor(P(t, { getOwnPropertyDescriptor: () => undefined }), k));
  tell("desc closed " + String(k), () => Object.getOwnPropertyDescriptor(P(Object.preventExtensions({ [k]: 1 }), { getOwnPropertyDescriptor: () => undefined }), k));
  tell("define " + String(k), () => Object.defineProperty(P({}, { defineProperty: () => true }), k, { value: 1 }));
  tell("define refused " + String(k), () => Object.defineProperty(P({}, { defineProperty: () => false }), k, { value: 1 }));
  tell("keys " + String(k), () => Reflect.ownKeys(P(t, { ownKeys: () => [] })));
  tell("keys closed " + String(k), () => Reflect.ownKeys(P(f, { ownKeys: () => ["zz"] })));
}
//# part
// set
tell("set without a setter", () => { P(setless, { set: () => true }).a = 1; });
tell("set with a setter", () => { P(getless, { set: () => true }).a = 1; return 1; });
tell("set same", () => { P(fixed(1), { set: () => true }).a = 1; return 1; });
tell("set same nan", () => { P(fixed(NaN), { set: () => true }).a = NaN; return 1; });
tell("set zeros", () => { P(fixed(0), { set: () => true }).a = -0; return 1; });
//# part
// getOwnPropertyDescriptor
for (const [t, name] of [[{}, "open"], [closed, "closed"], [{ a: 1 }, "has it"], [fixed(1), "fixed"], [Object.freeze({ a: 1 }), "frozen"], [Object.seal({ a: 1 }), "sealed"], [setless, "getter"], [getless, "setter"], [[1], "list"]])
  for (const d of [undefined, null, 1, "x", sym, {}, { value: 1 }, { value: 2, configurable: true }, { value: 1, writable: true, configurable: true, enumerable: true }, { value: 1, writable: false, configurable: false, enumerable: true }, { value: 1, writable: true, configurable: false, enumerable: true }, { value: 1, writable: false, configurable: false }, { get: undefined }, { get: undefined, configurable: true }, { set: undefined, enumerable: true, configurable: true }, { get: 1 }, { set: 1 }, { get() {}, value: 1 }, { get() {}, writable: true }])
    tell("desc " + name + " " + show(d), () => Object.getOwnPropertyDescriptor(P(t, { getOwnPropertyDescriptor: () => d }), "a"));
//# part
// defineProperty
for (const [t, name] of [[{}, "open"], [closed, "closed"], [{ a: 1 }, "has it"], [fixed(1), "fixed"], [Object.seal({ a: 1 }), "sealed"], [setless, "getter"], [getless, "setter"]])
  for (const d of [{}, { value: 1 }, { value: 2, configurable: true }, { configurable: false }, { writable: false, configurable: false }, { value: 1, writable: false }, { value: 2 }, { get: undefined }, { get: undefined, configurable: false }, { set: undefined }, { enumerable: true }, { enumerable: false }])
    tell("define " + name + " " + show(d), () => (Object.defineProperty(P(t, { defineProperty: () => true }), "a", d), "ok"));
//# part
// ownKeys
for (const l of [undefined, null, 1, "ab", {}, { length: 1 }, { length: 1, 0: "a" }, { length: "1", 0: "b" }, [1], [null], [undefined], [{}], [true], [1n], ["a", "a"], ["a", "b", "a", 1], [sym, sym], ["1", "1"], ["0", "1", "0"], ["b"], ["a", "b"], [sym], [], ["a"], [[]], ["length"], function (a, b) {}])
  for (const [t, name] of [[{}, "open"], [closed, "closed"], [fixed(1), "fixed"], [Object.preventExtensions({}), "closed and empty"]]) tell("keys " + name + " " + show(l), () => Reflect.ownKeys(P(t, { ownKeys: () => l })));
const two = Object.preventExtensions(Object.defineProperty({ first: 1, second: 2 }, "fixed", { value: 1 }));
tell("keys, which one is missed", () => Reflect.ownKeys(P(two, { ownKeys: () => ["second"] })));
tell("keys, which one is missed", () => Reflect.ownKeys(P(two, { ownKeys: () => ["second", "fixed", "more"] })));
tell("keys, more", () => Reflect.ownKeys(P(two, { ownKeys: () => ["second", "fixed", "more", "first"] })));
//# part
// prototypes
for (const p of [undefined, 1, "x", null, {}, Object.prototype, Array.prototype, sym]) {
  tell("proto open " + show(p), () => Object.getPrototypeOf(P({}, { getPrototypeOf: () => p })) === p);
  tell("proto closed " + show(p), () => Object.getPrototypeOf(P(closed, { getPrototypeOf: () => p })) === p);
  tell("set proto open " + show(p), () => (Object.setPrototypeOf(P({}, { setPrototypeOf: () => true }), p), "ok"));
  tell("set proto closed " + show(p), () => (Object.setPrototypeOf(P(closed, { setPrototypeOf: () => true }), p), "ok"));
  tell("set proto refused " + show(p), () => (Object.setPrototypeOf(P(closed, { setPrototypeOf: () => false }), p), "ok"));
  tell("Reflect set proto closed " + show(p), () => Reflect.setPrototypeOf(P(closed, { setPrototypeOf: () => 1 }), p));
}
for (const x of [true, false, 1, 0, "", undefined]) for (const [t, name] of [[{}, "open"], [closed, "closed"]]) {
  tell("extensible " + name + " " + show(x), () => Object.isExtensible(P(t, { isExtensible: () => x })));
  tell("prevent " + name + " " + show(x), () => (Object.preventExtensions(P(t, { preventExtensions: () => x })), "ok"));
  tell("freeze " + name + " " + show(x), () => (Object.freeze(P(t, { preventExtensions: () => x })), "ok"));
  tell("seal " + name + " " + show(x), () => (Object.seal(P(t, { preventExtensions: () => x })), "ok"));
  tell("Reflect prevent " + name + " " + show(x), () => Reflect.preventExtensions(P(t, { preventExtensions: () => x })));
}
//# part
// calls
const fn = function named(a) { return a; };
for (const x of [undefined, 1, null, {}, "x", sym]) { tell("construct " + show(x), () => new (P(fn, { construct: () => x }))()); tell("apply " + show(x), () => P(fn, { apply: () => x })()); }
tell("call no function", () => P({}, {})()); tell("call no function with a trap", () => P({}, { apply: () => 1 })());
tell("new no constructor", () => new (P(() => 1, {}))()); tell("new no constructor with a trap", () => new (P(() => 1, { construct: () => ({}) }))());
tell("call a class", () => P(class Abc {}, {})()); tell("new method", () => new (P({ m() {} }.m, {}))());
//# part
// all traps with something that is no function, and revoked
const ops = { get: (p) => p.a, set: (p) => { p.a = 1; }, has: (p) => "a" in p, deleteProperty: (p) => delete p.a, getOwnPropertyDescriptor: (p) => Object.getOwnPropertyDescriptor(p, "a"), defineProperty: (p) => Object.defineProperty(p, "a", { value: 1 }), ownKeys: (p) => Object.keys(p),
  getPrototypeOf: (p) => Object.getPrototypeOf(p), setPrototypeOf: (p) => Object.setPrototypeOf(p, null), isExtensible: (p) => Object.isExtensible(p), preventExtensions: (p) => Object.preventExtensions(p), apply: (p) => p(1), construct: (p) => new p(1) };
for (const name in ops) {
  for (const x of [1, "x", {}, [], sym, true, 1n, null, undefined, new Proxy({}, {}), Object.create(null), new (class Abc {})()]) tell(name + " is " + (x && typeof x === "object" ? "object" : show(x)), () => (ops[name](P(function () {}, { [name]: x })), "ok"));
  tell(name + " throws", () => ops[name](P(function () {}, { [name]() { throw 5; } })));
  tell(name + " with a getter that throws", () => ops[name](P(function () {}, { get [name]() { throw 6; } })));
  tell(name + " in a class", () => ops[name](P(function () {}, new (class Traps { get [name]() { return 8; } })())));
  const r = Proxy.revocable(function () {}, {}); r.revoke(); tell(name + " revoked", () => ops[name](r.proxy)); r.revoke();
  const q = Proxy.revocable(function () {}, {}); tell(name + " behind", () => { const p = P(q.proxy, {}); q.revoke(); return ops[name](p); });
}
//# part
const gone = Proxy.revocable([], {}); gone.revoke();
for (const [name, f] of Object.entries({ isArray: () => Array.isArray(gone.proxy), typeof: () => typeof gone.proxy, isView: () => ArrayBuffer.isView(gone.proxy), concat: () => [].concat(gone.proxy), json: () => JSON.stringify(gone.proxy), stringof: () => Object.prototype.toString.call(gone.proxy), text: () => `${gone.proxy}`, spread: () => [...gone.proxy], over: () => ({ ...gone.proxy }), freeze: () => Object.freeze(gone.proxy), isFrozen: () => Object.isFrozen(gone.proxy), instanceof: () => gone.proxy instanceof Object, forin: () => { for (const k in gone.proxy); }, again: () => typeof new Proxy(gone.proxy, {}), handler: () => typeof new Proxy({}, gone.proxy), handler2: () => new Proxy({}, gone.proxy).a, valueOf: () => gone.proxy + 1, assign: () => Object.assign({}, gone.proxy), entries: () => Object.entries(gone.proxy) })) tell("revoked " + name, f);
//# part
// making them
for (const a of [[], [1], [{}], [{}, 1], [null, {}], [{}, null], [sym, {}], ["x", {}]]) { tell("new Proxy " + show(a), () => typeof new Proxy(...a)); tell("revocable " + show(a), () => typeof Proxy.revocable(...a).proxy); }
tell("Proxy without new", () => Proxy({}, {})); tell("extends Proxy", () => { class X extends Proxy {} return 1; });
tell("Proxy", () => [Proxy.name, Proxy.length, "prototype" in Proxy, Proxy.revocable.name, Proxy.revocable.length, Object.getOwnPropertyNames(Proxy).sort()]);
{ const r = Proxy.revocable({}, {}); tell("revocable", () => [Object.keys(r), r.revoke.name, r.revoke.length, r.revoke(), r.revoke(), typeof r.proxy, "prototype" in r.revoke, Object.getOwnPropertyNames(r.revoke)]); tell("new revoke", () => new r.revoke()); }
tell("new revocable", () => new Proxy.revocable({}, {}));
//# part
// no trap, and the object behind says no
for (const [name, t] of Object.entries({ frozen: Object.freeze({ a: 1 }), closed, setless, list: Object.freeze([1]), above: Object.create(Object.freeze({ a: 1 })), again: P(Object.freeze({ a: 1 }), {}), again2: P({}, { set: () => false, deleteProperty: () => false, defineProperty: () => false, preventExtensions: () => false, setPrototypeOf: () => false }) })) {
  const p = P(t, {});
  tell("through " + name + " set", () => { p.a = 2; }); tell("through " + name + " set new", () => { p.b = 2; }); tell("through " + name + " set 0", () => { p[0] = 2; }); tell("through " + name + " delete", () => delete p.a); tell("through " + name + " delete 0", () => delete p[0]);
  tell("through " + name + " define", () => (Object.defineProperty(p, "a", { value: 3 }), "ok")); tell("through " + name + " define new", () => (Object.defineProperty(p, "c", { value: 3 }), "ok"));
  tell("through " + name + " proto", () => (Object.setPrototypeOf(p, Array.prototype), "ok")); tell("through " + name + " prevent", () => (Object.preventExtensions(p), "ok")); tell("through " + name + " freeze", () => (Object.freeze(p), "ok"));
}
{ const o = {}, p = P(o, {}); tell("cyclic", () => (Object.setPrototypeOf(o, p), "ok")); tell("cyclic", () => Object.setPrototypeOf(p, Object.create(o)) === p); }
{ const a = P(Object.freeze({ x: 1 }), {}), o = Object.create(a); tell("inherited", () => { o.x = 2; }); tell("inherited", () => { o.y = 2; return Object.keys(o); }); const q = Object.create(P({}, { set: () => false })); tell("inherited refusal", () => { q.z = 1; }); }
//# part
// What was revoked is called null
{ const { proxy, revoke } = Proxy.revocable({}, {}), deep = new Proxy(proxy, {}), f = Proxy.revocable(function () {}, {}); revoke(); f.revoke(); const o = Object.defineProperty({}, "a", { value: "text" });
  for (const v of [proxy, deep, f.proxy]) { tell("got", () => new Proxy(o, { get: () => v }).a); tell("expected", () => new Proxy(Object.defineProperty({}, "a", { value: v }), { get: () => 1 }).a); tell("name", () => Reflect.ownKeys(new Proxy({}, { ownKeys: () => [v] }))); }
  for (const v of [proxy, deep]) { tell("trap", () => new Proxy({}, { get: v }).a); tell("getter", () => Object.defineProperty({}, "a", { get: v })); tell("construct", () => Reflect.construct(v, [])); tell("constructed", () => Reflect.construct(Object, [], v)); tell("apply", () => Reflect.apply(v, 1, [])); } }
