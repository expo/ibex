"use strict";
// Getters that only hand something on, as bundlers make them, and what happens when what they lead to changes. Also private fields, statics, `super`, `arguments` and classes in boxes.
let seed = 99; const rnd = n => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n };
let sum = 0; const hash = s => { s = String(s); for (let i = 0; i < s.length; i++) sum = (Math.imul(sum, 31) + s.charCodeAt(i)) | 0 };
let one = 1, two = "zwei", three = { a: 1 }, late, many = [1, 2]; const setAll = i => { one = i; two = "t" + i; three = i % 3 ? { a: i } : null; many = [i] };
const exp = (to, all) => { for (const k in all) Object.defineProperty(to, k, { get: all[k], enumerable: true, configurable: true }); return to };
const mod = exp({}, { one: () => one, two: () => two, three: () => three, late: () => late, many: () => many, fn: () => setAll });
const copy = (to, from) => { for (const k of Object.getOwnPropertyNames(from)) if (!Object.prototype.hasOwnProperty.call(to, k)) Object.defineProperty(to, k, { get: () => from[k], enumerable: true, configurable: true }); return to };
const bound = (to, from) => { for (const k of Object.keys(from)) Object.defineProperty(to, k, { enumerable: true, configurable: true, get: function (key) { return this[key] }.bind(from, k) }); return to };
const plain = { x: 1, y: "why", deep: { z: 2 }, f(a) { return a + 1 } }, b1 = bound({}, plain), b2 = bound({}, b1), b3 = bound({}, mod), c1 = copy({}, mod), c2 = copy({}, b1);
const all = [mod, b1, b2, b3, c1, c2, plain, { one: "own", x: "own", two: 2 }], X = o => o.x, ONE = o => o.one, TWO = o => o.two, LATE = o => o.late, DEEP = o => o.deep, THREE = o => o.three, at = (o, k) => o[k], KS = ["x", "y", "one", "two", "three", "late", "nope"];
const say = v => typeof v === "object" ? JSON.stringify(v) : typeof v === "function" ? "fn" : String(v), tried = (f, a, b) => { try { return say(f(a, b)) } catch (e) { return e.constructor.name } };
for (let i = 0; i < 6000; i++) {
  const o = all[rnd(all.length)]; hash(tried([X, ONE, TWO, LATE, DEEP, THREE][rnd(6)], o)); hash(tried(at, o, KS[rnd(7)])); hash(tried(ONE, mod)); hash(tried(X, b2));
  if (rnd(9) === 0) setAll(i); if (i === 1500) late = "now"; if (rnd(40) === 0) plain.x = i; if (rnd(50) === 0) plain.y = { i }; if (rnd(90) === 0) plain.deep = null;
  if (rnd(200) === 0) { delete plain.x; hash(tried(X, b2)); plain.x = "again" + i } if (rnd(200) === 0) { Object.defineProperty(plain, "x", { get() { return "g" + i }, configurable: true, enumerable: true }); hash(tried(X, b1) + tried(X, b2) + tried(X, c2)); Object.defineProperty(plain, "x", { value: i, writable: true, configurable: true, enumerable: true }) }
  if (rnd(300) === 0) { Object.defineProperty(b1, "x", { get: () => { hash("ran"); return "ran" } }); hash(tried(X, b2)); hash(tried(X, b1)); Object.defineProperty(b1, "x", { configurable: true, enumerable: true, get: function (key) { return this[key] }.bind(plain, "x") }) }
  if (i % 1000 === 999) console.log(i, sum);
}
{ let runs = 0; const o = {}; Object.defineProperty(o, "p", { get: function (k) { runs++; return this[k] }.bind({ q: 5 }, "q") }); const P = o => o.p; let s = 0; for (let i = 0; i < 50; i++) s += P(o); console.log(s, runs) }
{ const f = function (k) { return this[k] }.bind([7, 8], 1); const o = Object.defineProperty({}, "p", { get: f }), P = o => o.p; let s = 0; for (let i = 0; i < 50; i++) s += P(o); console.log(s, f(), f()) }
{ const o = Object.defineProperty({}, "p", { get: () => tdz }), P = o => { try { return o.p } catch (e) { return e.name } }; console.log(P(o), P(o)); let tdz = 3; console.log(P(o)) }
// Private names, statics and super at places that meet several kinds.
class A { #a = 1; #m() { return "pm" } static #count = 0; static s = 1; constructor(v) { if (v !== undefined) this.#a = v; A.#count++ } get a() { return this.#a } set a(v) { this.#a = v } add(o) { return this.#a + o.#a } static has(o) { return #a in o } call(o) { return o.#m() } static get count() { return A.#count } who() { return "A" } static of() { return this.s } bump() { return this.#a++ + ++this.#a } }
class B extends A { #a = "b"; static s = 2; get b() { return this.#a } who() { return "B" + super.who() } static of() { return "B" + super.of() } add(o) { return super.add(o) + 1 } } class C extends B { static s = "c"; who() { return "C" + super.who() + super.nope } }
const objs = [new A, new B(2), new C(3), {}, null, 5, new A("t"), Object.create(new A(9)), new Proxy(new A(1), {})], cls = [A, B, C, class extends A { }, Object, null];
for (let i = 0; i < 5000; i++) {
  const o = objs[rnd(9)], p = objs[rnd(9)], c = cls[rnd(6)]; hash(tried(o => o.a, o)); hash(tried((o, p) => o.add(p), o, p)); hash(tried(o => A.has(o), o)); hash(tried((o, p) => o.call(p), o, p)); hash(tried(o => o.who(), o)); hash(tried(o => o.bump(), o)); hash(tried((o, v) => { o.a = v; return o.a }, o, i)); hash(tried(c => c.of() + c.s, c)); hash(tried(c => c.count, c)); hash(tried(o => o.b, o));
  if (rnd(100) === 0) { A.s = i; hash(tried(c => c.s, B) + tried(c => c.s, cls[3])) } if (rnd(300) === 0) { delete C.s; hash(tried(c => c.s, C)) } if (rnd(300) === 0) { const was = A.prototype.who; A.prototype.who = function () { return "patched" }; hash(tried(o => o.who(), objs[2])); A.prototype.who = was }
  if (i % 1000 === 999) console.log(i, sum);
}
// `arguments` of all kinds, handed on.
const num = function () { let s = arguments.length; for (let i = -1; i <= arguments.length; i++) s += "," + say(arguments[i]); return s }, on = function () { return num.apply(null, arguments) }, on2 = function (a, ...r) { return num(...r, a) + num.apply(this, r) }, nth = function (k) { return arguments[k] }, set = function (a) { arguments[0] = "x"; arguments[5] = 1; return a + arguments.length + arguments[0] + arguments[5] };
for (const l of [[], [1], [1, "t"], [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11], [, 1], Array.from({ length: 300 }, (_, i) => i)]) { hash(num(...l)); hash(on(...l)); hash(on2(...l)); hash(num.apply(null, l)); for (const k of [0, 1, -1, 1.5, "1", "length", 7, NaN, null]) hash(say(nth(k, ...l))); hash(set(...l)); hash(Math.max(...l.slice(1)) + String.fromCharCode(...l.slice(0, 20)) + [].concat(...l)) } console.log(sum);
{ const l = Array.from({ length: 5000 }, (_, i) => i * 7 % 5003); console.log(Math.max(...l), Math.min.apply(null, l), num(...l).length, on(...l).length, [].push(...l), String.fromCharCode(...l).length) }
