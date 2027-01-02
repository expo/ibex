"use strict";
// One case for each thing that the engine holds while something of the program runs. Everything is made in functions that are over by then, so that no register has it either,
// and `junk` fills what a collection takes away. Without the hold a case gives something else.
const pad = () => { let n = 0; for (let i = 0; i < 4; i++) n += [i, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16].length; return n; };
const junk = () => { const l = []; [0, 1].forEach(() => { for (let i = 0; i < 30; i++) l.push([i], { i, s: "x" + i }, () => i, "junk-" + i + "-" + l.length, { mark: "wrong", v: "wrong", a: "wrong" }); }); return l.length + 60; };     // 360
// One collection, and then enough to fill every place that is free, with things that look like what was there. Free places are taken from the lowest on, so all of this has to live at the same time
const flood = () => { junk(); const l = []; for (let i = 0; i < 5000; i++) l.push([i], { a: "wrong", b: i }, { mark: "wrong", get: i }, "flood-" + i + "-" + l.length); return l.length; };
const fix = (o, k, d) => Object.defineProperty(o, k, d);
const alone = (f) => { pad(); const x = f(); pad(); return x; };
const text = (s) => alone(() => s + "-" + junk());        // a new text
const fresh = (s) => alone(() => ({ v: text(s) }));
const Lone = Proxy, lonely = (t, h) => alone(() => new Lone(t, h));
// A key that nobody has: the first of two equal texts is the one that the engine knows, and the program goes on with the other
const pair = (s) => alone(() => [text(s), text(s)]), use = (l, i) => { const k = l[i]; l[i] = null; return k; }, first = (l) => use(l, 0) in {};
const key = (l) => { first(l); return use(l, 1); };
const tell = (name, f) => { let r; try { r = f(); } catch (e) { r = e instanceof Error ? e.name + ": " + e.message : "threw"; } junk(); console.log(name + " -> " + (typeof r === "object" && r !== null ? JSON.stringify(r) : String(r))); };
const via = (name, before, f) => { const h = {}; Object.defineProperty(h, name, { configurable: true, get: alone(() => function () { before(); junk(); return f; }) }); return h; };
const from = (name) => (...a) => { junk(); const r = Reflect[name](...a); return r; };

// A trap that a getter gives. The proxy was only a prototype, and is none any more: its target has to stay
const above = (t, h) => { const o = {}; h.o = o; Object.setPrototypeOf(o, lonely(t, h)); return o; };
const leaves = (name) => { const h = via(name, () => { Object.setPrototypeOf(h.o, null); delete h.o; }, undefined); return h; };
{ const o = alone(() => above(fresh("target"), leaves("get"))); tell("target after a getter for a trap", () => o.v); }
{ const o = alone(() => above(alone(() => ({ get a() { return this === o ? text("got") : "?"; } })), leaves("get"))); tell("getter of a target", () => o.a); }
{ const o = alone(() => above(alone(() => fix({}, "a", { set(x) { fix(this, "b", { value: text("set " + x) }); } })), leaves("set"))); tell("setter of a target", () => { o.a = 1; return o.b; }); }
const rules = { get: (p, k) => p[k], set: (p, k) => { p[k] = 1; }, has: (p, k) => k in p, deleteProperty: (p, k) => delete p[k], getOwnPropertyDescriptor: (p, k) => Object.getOwnPropertyDescriptor(p, k), defineProperty: (p, k) => Reflect.defineProperty(p, k, { value: 1 }) };
const lies = { get: 5, set: true, has: false, deleteProperty: true, getOwnPropertyDescriptor: undefined, defineProperty: true };
for (const name of Object.keys(rules)) {
  // The key while a getter gives the trap, and after the trap, when a proxy behind this one is asked for it. The trap itself takes nothing, so its registers don't have it
  const box = {}, p = alone(() => lonely({}, via(name, junk, (t, k) => { box.k = k; return lies[name]; }))), l = pair("k"), q = pair("k");
  tell("key for " + name, () => { rules[name](p, key(l)); return box.k; });
  const behind = alone(() => lonely(lonely({}, { getOwnPropertyDescriptor: (t, k) => { box.k = k; } }), { [name]: function () { flood(); return lies[name]; } }));
  tell("key after " + name, () => { rules[name](behind, key(q)); return box.k; });
  // The handler: the trap takes it away from the proxy, and then looks at it as `this`
  let gone; const r = alone(() => Proxy.revocable({}, alone(() => ({ mark: text("handler"), [name]: function () { gone(); flood(); box.k = this.mark; return lies[name]; } })))); gone = r.revoke;
  tell("handler of " + name, () => { rules[name](r.proxy, "k"); return box.k; });
}
const others = { getPrototypeOf: [(p) => Object.getPrototypeOf(p), null], setPrototypeOf: [(p) => Reflect.setPrototypeOf(p, null), false], isExtensible: [(p) => Object.isExtensible(p), true], preventExtensions: [(p) => Reflect.preventExtensions(p), false], ownKeys: [(p) => Reflect.ownKeys(p).length, []], apply: [(p) => p(), 1], construct: [(p) => typeof new p(), {}] };
for (const [name, [f, x]] of Object.entries(others)) {
  const box = {}; let gone; const r = alone(() => Proxy.revocable(name === "apply" || name === "construct" ? function () {} : {}, alone(() => ({ mark: text("handler"), [name]: function () { gone(); flood(); box.k = this.mark; return x; } })))); gone = r.revoke;
  tell("handler of " + name, () => { f(r.proxy); return box.k; });
}
// The target after the trap: the proxy was a prototype, and the trap takes it out of there
for (const [name, f] of Object.entries({ get: (o) => o.a, set: (o) => { o.a = 1; }, has: (o) => "a" in o, getPrototypeOf: (o) => o instanceof Array })) {
  let o; const h = { [name]: function () { Object.setPrototypeOf(o, null); flood(); return name === "getPrototypeOf" ? null : lies[name]; } };
  o = alone(() => above(name === "getPrototypeOf" ? alone(() => Object.preventExtensions([1])) : alone(() => fix({}, "a", { value: text("is") })), h)); delete h.o; tell("target after " + name, () => f(o));
}
// For the rest it is what a function has just given: compiled code doesn't keep that
let lone; const take = () => { const p = lone; lone = null; return p; }, put = (name, x, closed) => { lone = alone(() => lonely(alone(() => { const t = fix(fix({}, "b", { value: text("b") }), "a", { value: text("is") }); return closed ? Object.preventExtensions(t) : t; }), { [name]: function () { flood(); return x; } })); };
put("deleteProperty", true); tell("target after deleteProperty", () => delete take().a);
put("getOwnPropertyDescriptor", undefined); tell("target after getOwnPropertyDescriptor", () => Object.getOwnPropertyDescriptor(take(), "a"));
put("defineProperty", true); tell("target after defineProperty", () => Object.defineProperty(take(), "a", { value: 1 }));
put("defineProperty", true); tell("target after defineProperty 2", () => Reflect.defineProperty(take(), "a", { value: 1 }));
put("ownKeys", []); tell("target after ownKeys", () => Reflect.ownKeys(take())); put("ownKeys", []); tell("target after ownKeys 2", () => { for (const k in take()); });
put("setPrototypeOf", true, true); tell("target after setPrototypeOf", () => Reflect.setPrototypeOf(take(), Array.prototype));
put("isExtensible", false); tell("target after isExtensible", () => Reflect.isExtensible(take()));
put("preventExtensions", true); tell("target after preventExtensions", () => Reflect.preventExtensions(take()));
// Behind a proxy there is another one, whose traps run in the checks
const inner = (t, ...names) => { const h = {}; for (const n of names) h[n] = from(n); return lonely(t, h); };
{ const p = alone(() => lonely(inner({ a: 1 }, "getOwnPropertyDescriptor"), { get: () => fresh("result") })); tell("result of get", () => p.a.v); }
{ const p = alone(() => lonely(inner({}, "getOwnPropertyDescriptor"), { getOwnPropertyDescriptor: () => alone(() => ({ value: text("desc"), configurable: true, writable: true })) })); tell("result of getOwnPropertyDescriptor", () => Object.getOwnPropertyDescriptor(p, "a")); }
{ const p = alone(() => lonely(inner({}, "isExtensible"), { getOwnPropertyDescriptor: () => alone(() => ({ value: text("desc"), configurable: true })) })); tell("result, extensible", () => Object.getOwnPropertyDescriptor(p, "a")); }
const same = (name) => { const t = alone(() => fix({}, "a", { value: text("same") })); return lonely(t, { getOwnPropertyDescriptor: () => alone(() => ({ value: text("same"), configurable: false, writable: false, enumerable: false })), isExtensible: (t) => { junk(); return Reflect.isExtensible(t); } }); };
{ const p = alone(() => lonely(same(), { getOwnPropertyDescriptor: () => alone(() => ({ get value() { junk(); return text("same"); }, writable: false, configurable: false })) })); tell("value of the target", () => Object.getOwnPropertyDescriptor(p, "a")); }
{ const p = alone(() => lonely(same(), { defineProperty: () => true })); tell("value of the target when defining", () => Reflect.defineProperty(p, "a", { value: text("same") })); }
{ const p = alone(() => lonely(inner({}, "isExtensible", "getOwnPropertyDescriptor", "ownKeys"), { ownKeys: () => alone(() => [text("k1"), text("k2"), text("k3")]) })); tell("keys that a trap gave", () => Reflect.ownKeys(p).join()); }
{ const p = alone(() => lonely({}, { ownKeys: () => alone(() => ({ get length() { junk(); return 3; }, get 0() { return text("g0"); }, get 1() { return text("g1"); }, get 2() { junk(); return text("g2"); } })) })); tell("keys from getters", () => Reflect.ownKeys(p).join()); }
{ const t = alone(() => lonely({}, { ownKeys: () => alone(() => [text("i1"), text("i2"), text("i3"), text("i4")]), getOwnPropertyDescriptor: () => { junk(); return { value: 1, configurable: true }; } })), asked = []; const h = { ownKeys: () => ["a"] }; const p = alone(() => lonely(lonely({}, { ownKeys: () => alone(() => [text("i1"), text("i2"), text("i3"), text("i4")]), getOwnPropertyDescriptor: (t, k) => { junk(); asked.push(k); return { value: 1, configurable: true }; } }), h)); tell("keys of the target", () => { Reflect.ownKeys(p); return asked.join(); }); tell("keys of the target 2", () => Reflect.ownKeys(t).join()); }
{ const up = () => alone(() => ({ v: text("proto") })); const p = alone(() => lonely(inner({}, "isExtensible"), { getPrototypeOf: up })); tell("prototype that a trap gave", () => Object.getPrototypeOf(p).v); }
{ const p = alone(() => lonely(inner({}, "isExtensible"), { setPrototypeOf: () => { junk(); return true; } })); tell("prototype to set", () => Reflect.setPrototypeOf(p, fresh("up"))); }
// What is defined is only in the engine: a method of lists makes something of the program
{ const made = [], L = function () { return lonely({}, via("defineProperty", junk, (t, k, d) => { junk(); made.push(k, d.value.v); return true; })); }, l = [1, 2]; l.constructor = { [Symbol.species]: L }; tell("value to define", () => { l.map((x) => fresh("m" + x)); return made.join(); }); }
{ const made = [], p = alone(() => lonely({}, via("defineProperty", junk, (t, k, d) => { junk(); made.push(k, d.get()); return Reflect.defineProperty(t, k, d); }))); tell("getter to define", () => { Object.defineProperty(p, "a", { get get() { return alone(() => { const x = text("g"); return () => x; }); }, configurable: true }); return made.join(); }); }
{ const made = [], p = alone(() => lonely(inner({}, "getOwnPropertyDescriptor"), { defineProperty: (t, k, d) => { junk(); made.push(d.value.v); return true; } })); tell("value to define after the trap", () => { Object.defineProperty(p, "a", { get value() { return fresh("d"); }, configurable: true }); return made.join(); }); }
// Calls
{ const p = alone(() => lonely(alone(() => function () { return this.v; }), { apply: (t, self, l) => { junk(); return Reflect.apply(t, self, l) + l.map((x) => x.v).join(); } })); tell("arguments", () => p.call(fresh("this"), fresh("a"), fresh("b"))); }
{ const o = alone(() => { const o = {}; Object.defineProperty(o, "f", { configurable: true, get: lonely(function () { return text("getter"); }, via("apply", () => delete o.f, undefined)) }); return o; }); tell("target of a call", () => o.f); }
{ const p = alone(() => lonely(class { constructor(x) { this.x = x.v; } }, via("construct", junk, (t, l, n) => { junk(); return Reflect.construct(t, l, n); }))); tell("construct", () => new p(fresh("c")).x); }
// Reflect
{ const l = pair("r"); tell("key of Reflect.defineProperty", () => { const o = {}; const k = key(l); Reflect.defineProperty(o, k, { get value() { junk(); return 1; }, enumerable: true }); return Object.keys(o).join(); }); }
{ const key = () => ({ toString() { return text("made"); } }); tell("key from an object", () => { const log = []; const p = lonely({}, via("set", junk, (t, k) => { junk(); log.push(k); return true; })); Reflect.set(p, key(), 1); const q = lonely({}, via("has", junk, (t, k) => { junk(); log.push(k); return true; })); Reflect.has(q, key()); return log.join(); }); }
{ const p = alone(() => lonely({ "f1-360": 1, "f2-360": 2 }, { ownKeys: () => alone(() => [text("f1"), text("f2")]), getOwnPropertyDescriptor: (t, k) => { junk(); return Reflect.getOwnPropertyDescriptor(t, k); }, isExtensible: (t) => Reflect.isExtensible(t) })); Object.freeze(p); tell("is it frozen", () => Object.isFrozen(p)); tell("is it sealed", () => Object.isSealed(p)); tell("keys", () => Object.keys(p).join()); }
// Up the prototypes, where a trap makes the next one
const next = (t) => alone(() => lonely({}, { getPrototypeOf: () => { junk(); return t(); } })), silent = (t) => alone(() => lonely(t, { getOwnPropertyDescriptor: (t, k) => { flood(); return Reflect.getOwnPropertyDescriptor(t, k); } }));
{ const line = () => { junk(); let o = {}; for (let i = 0; i < 5000; i++) o = Object.create(o); return o; }, F = lonely(function () {}, { get: (t, k) => k === "prototype" ? alone(() => Object.create(null)) : t[k] }); tell("instanceof something new", () => next(line) instanceof F); tell("the same by hand", () => Function.prototype[Symbol.hasInstance].call(F, next(line))); }
{ const up = Object.create(null, { x: { get: () => 1 }, seen: { value: 1, enumerable: true } }), p = next(() => silent(alone(() => Object.create(up)))); tell("__lookupGetter__ above something new", () => typeof Object.prototype.__lookupGetter__.call(p, "x")); tell("for in above something new", () => { const l = []; for (const k in p) l.push(k); return l.join(); }); }
{ const seen = [], l = pair("g"), q = lonely({}, { getOwnPropertyDescriptor: (t, k) => { seen.push(k); } }), p = lonely({}, { getOwnPropertyDescriptor: () => { flood(); }, getPrototypeOf: () => q }); tell("key of __lookupGetter__", () => { Object.prototype.__lookupGetter__.call(p, key(l)); return seen.join(); }); }
