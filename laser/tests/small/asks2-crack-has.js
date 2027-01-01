"use strict";
// Made by tmp/make: one line of a program meets many kinds of values, in an order that a seed decides.
let seed = 4242; const rnd = n => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n };
Function.prototype.toString = function () { return "fn" }; // what a function was written like isn't kept
const S = Symbol("s"), T = Symbol("t");
class P { constructor(x) { this.x = x; this.y = x + 1 } get z() { return this.x + 100 } m(a) { return this.x + a } static s = 7; static sm(a) { return a * 2 } }
class Q extends P { constructor(x) { super(x); this.w = "w" + x } m(a) { return super.m(a) + 1 } set v(a) { this.y = a } get v() { return this.y } }
class R { #p = 1; constructor() { this.n = null; this.list = [1, 2] } get p() { return this.#p } x() { return "method" } bump() { return ++this.#p } static has(o) { return #p in o } }
class L extends Array { sum() { let s = 0; for (const x of this) s += x; return s } }
class E2 extends Error { constructor(m) { super(m); this.x = "ex"; this.name = "E2" } }
function Old(x) { this.x = x } Old.prototype.m = function (a) { return "old" + this.x + a }; Old.prototype.y = "up";
function argsOf() { return arguments } function sloppy(a, b) { return arguments }
const dict = n => { const d = {}; for (let i = 0; i < n; i++) d["k" + i] = i; return d };
const NAMES = ["x", "y", "z", "w", "m", "length", "name", "size", "message", "constructor", "k1", "k3", "toString", "lastIndex", "prototype", "nope", "v", "description", "s", "0"];
const KEYS = [0, 1, 2, 3, 7, -1, 1.5, "0", "1", "01", "x", "y", "length", "k1", S, T, -0, 4294967295, 4294967294, 1e21, NaN, undefined, null, true, "-0", "1.5", "NaN", "", "name", "é", "m", 5n, "constructor", "toString"];
const kinds = [
  i => new P(i), i => new Q(i), i => new R(), i => { const p = new P(i); p.extra = 1; return p }, i => { const p = new Q("t"); delete p.x; return p },
  i => ({ x: i }), i => ({ y: i, x: "t" + i }), i => ({ x: null, y: [i], length: 3 }), i => ({ z: 1.5, x: i / 2 }), i => ({ get x() { return "got" + i }, y: 2 }), i => ({ set x(v) { this.y = v }, y: 2 }),
  i => Object.freeze({ x: i, y: "f" }), i => Object.seal({ x: i, k1: 2 }), i => Object.preventExtensions({ y: i }), i => Object.freeze(new P(i)),
  i => dict(3), i => { const d = dict(20); d.x = i; return d }, i => { const d = {}; d["x" + ""] = i; d[S] = "sym"; d[1] = "one"; return d }, i => Object.create(null), i => Object.assign(Object.create(null), { x: i, k1: 4 }),
  i => JSON.parse('{"x":' + i + ',"y":{"a":1},"1":"n"}'), i => Object.create(new P(i)), i => Object.create({ x: "above", get y() { return "g" } }), i => Object.create([1, 2, i]),
  i => new Map([["x", i], [1, 2]]), i => new Set([1, i]), i => new WeakMap(), i => new Date(i * 1000), i => /x(\d)/g, i => new Error("m" + i), i => new E2("n" + i), i => new TypeError("t"),
  i => function f(a, b) { return a }, i => (a) => a + 1, i => P, i => Q, i => Old, i => new Old(i), i => { const f = function () { return this }; f.x = i; f.k1 = "kf"; return f }, i => P.prototype.m.bind(new P(i)), i => Math.max, i => Math, i => async x => x, i => (function* () { yield i })(), i => Promise.resolve(i),
  i => [1, 2, 3 + i], i => [1.5, i, -0], i => ["a", "b" + i], i => [i, "t", null, { x: 1 }], i => [], i => [1, , 3], i => { const a = [1, 2, 3]; a.x = "ax"; return a }, i => [[1, 2], [3, i]], i => [{ x: i }, { x: 2 }], i => Object.freeze([1, i]), i => Object.freeze([]), i => L.from([1, 2, i]), i => { const a = [5, 6]; a[7] = 1; return a }, i => [true, false],
  i => argsOf(i, "b"), i => sloppy(1, 2, 3), i => new Uint8Array([1, 2, i & 255]), i => new Float64Array([0.5, i]), i => new BigInt64Array([5n, 6n]), i => new Int32Array(0), i => new ArrayBuffer(8), i => new DataView(new ArrayBuffer(4)), i => new Uint8Array([9, 8, 7, 6]).subarray(1),
  i => "x", i => "", i => "text " + i, i => "é€" + i, i => ("long enough to be cut " + i).slice(3, 15), i => i, i => i + 0.5, i => -0, i => NaN, i => true, i => false, i => null, i => undefined, i => S, i => Symbol(), i => 5n, i => 12345678901234567890n,
  i => new String("abc" + i), i => new Number(i), i => new Boolean(false), i => Object(S), i => Object(3n),
  i => new Proxy({ x: i, y: 1 }, {}), i => new Proxy({ x: i }, { get(t, k, r) { return typeof k === "symbol" ? undefined : "trap " + k }, has(t, k) { return k === "zz" }, deleteProperty() { return true }, set() { return true } }), i => new Proxy([1, 2], {}), i => new Proxy(function (a) { return a }, {}), i => Object.create(new Proxy({ x: "pp" }, {})),
  i => globalThis, i => JSON,
];
function tag(v) {
  switch (typeof v) {
    case "number": return Object.is(v, -0) ? "-0" : "" + v;
    case "string": return JSON.stringify(v);
    case "undefined": case "boolean": return "" + v;
    case "bigint": return v + "n";
    case "symbol": return v.toString();
    case "function": return "fn";
  }
  if (v === null) return "null"; if (v === globalThis) return "global";
  return Object.prototype.toString.call(v);
}
let sum = 0, count = 0; const hash = s => { for (let i = 0; i < s.length; i++) sum = (Math.imul(sum, 31) + s.charCodeAt(i)) | 0; count++ };
const attempt = (f, a, b, c) => { try { return tag(f(a, b, c)) } catch (e) { return "!" + (e && e.constructor ? e.constructor.name : tag(e)) } };
const show = { t: '', join() { return this.t } };
const note = (what, k, r) => { const s = what + " " + k + " " + r; hash(s); if (rnd(397) === 0) show.t += s + '\n' };
// What the program changes between the calls. Each is undone some time later.
let undone = null; const undo = { push(f) { undone = { f, up: undone } }, pop() { const f = undone.f; undone = undone.up; return f }, get length() { return undone ? 1 : 0 } }; const def = (o, k, d) => { const was = Object.getOwnPropertyDescriptor(o, k); if (was && !was.configurable) return; Object.defineProperty(o, k, { configurable: true, ...d }); undo.push(() => { if (was) Object.defineProperty(o, k, was); else delete o[k] }) };
const places = [P.prototype, Q.prototype, Old.prototype, R.prototype, L.prototype, E2.prototype, Object.prototype, Error.prototype, Function.prototype, Map.prototype, String.prototype, Number.prototype, Date.prototype, RegExp.prototype, Symbol.prototype, Boolean.prototype, BigInt.prototype, P, Q];
const changes = [
  () => def(places[rnd(places.length)], ["x", "y", "w", "k1", "nope", "v"][rnd(6)], { value: "put" + rnd(9), writable: true, enumerable: false }),
  () => def(places[rnd(places.length)], ["x", "y", "w", "k1", "nope"][rnd(5)], { get() { return "getter" }, set(v) { count++ } }),
  () => def(places[rnd(places.length)], ["x", "y", "k3", "nope", S][rnd(5)], { value: "fixed", writable: false }),
  () => { if (undo.length) undo.pop()() }, () => { while (undo.length) undo.pop()() },
];
changes.push(...[
  () => def(Array.prototype, [1, 3, 7, "0", "x", "k1"][rnd(6)], { value: "ap", writable: true }), () => def(Object.prototype, [2, 7, "1", "length", "size"][rnd(5)], { value: "op", writable: true }), () => def(String.prototype, [9, 3, "k3"][rnd(3)], { value: "sp" }),
  () => def(Array.prototype, [2, 5][rnd(2)], { get() { return "ag" }, set(v) { count++ } }), () => def(Uint8Array.prototype, ["x", "nope"][rnd(2)], { value: "tp" }), () => def(Function.prototype, ["x", "s", "k1"][rnd(3)], { get() { return "fg" } }), () => def(Map.prototype, "size", { get() { return "ms" } })]);
const settle = () => { while (undo.length) undo.pop()() };
const ups = [new P("np"), Old.prototype, null, { y: "np" }, Array.prototype];
const inn = (k, o) => k in o, del = (o, k) => delete o[k], delx = o => delete o.x, own = (o, k) => Object.prototype.hasOwnProperty.call(o, k), own2 = (o, k) => Object.hasOwn(o, k), en = (o, k) => Object.prototype.propertyIsEnumerable.call(o, k), xin = o => "x" in o, meth = (o, k) => o.hasOwnProperty(k);
const cs = [P, Q, R, L, E2, Old, Error, Object, Array, Function, Map, Date, RegExp, Promise, P.bind(null), new Proxy(P, {}), { [Symbol.hasInstance](v) { return typeof v === "string" } }, class { static [Symbol.hasInstance](v) { count++; return !!v } }, 5, null, {}, Math.max, x => x];
const is = (v, c) => v instanceof c, isP = v => v instanceof P, isOld = v => v instanceof Old, isE = v => v instanceof Error, isA = v => v instanceof Array, isO = v => v instanceof Object;
const keysOf = o => { let s = ""; for (const k in o) s += k + ","; return s };
for (let round = 0; round < 16; round++) {
  settle();
  const all = kinds.map((f, i) => f(rnd(5) + i));
  for (let i = 0; i < 260; i++) {
    const v = all[rnd(all.length)], k = KEYS[rnd(KEYS.length)], c = cs[rnd(cs.length)];
    if (v === globalThis || v === Math || v === JSON) continue;
    note("in", tag(k), attempt(inn, k, v)); note("own", tag(k), attempt(own, v, k) + attempt(own2, v, k) + attempt(en, v, k)); note("meth", tag(k), attempt(meth, v, k)); note("xin", "", attempt(xin, v));
    note("is", tag(c), attempt(is, v, c)); note("isn", "", attempt(isP, v) + attempt(isOld, v) + attempt(isE, v) + attempt(isA, v) + attempt(isO, v));
    if (rnd(5) === 0 && v !== Math.max && v !== P && v !== Q && v !== Old) { note("del", tag(k), attempt(del, v, k)); note("delx", "", attempt(delx, v)); note("then", tag(k), attempt(inn, k, v) + attempt(keysOf, v)) }
    if (rnd(12) === 0) changes[rnd(changes.length)]();
    if (rnd(40) === 0) { const o = all[rnd(all.length)]; if (o !== globalThis && o !== Math && o !== JSON && o !== Math.max && o !== P && o !== Q && o !== Old) try { if (rnd(3) === 0) Object.freeze(o); else Object.setPrototypeOf(o, ups[rnd(5)]) } catch (e) { hash("frozen " + e.name) } }
    if (rnd(150) === 0) { const was = Old.prototype; Old.prototype = rnd(2) ? { x: "new" } : P.prototype; note("moved", "", all.map(o => attempt(isOld, o)).join()); Old.prototype = was }
  }
  if (round % 8 === 7) console.log(round, sum, count);
}
settle(); console.log(show.join("\n"));
