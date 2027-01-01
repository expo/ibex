"use strict";
// Made by tmp/make: one line of a program meets many kinds of values, in an order that a seed decides.
let seed = 12345; const rnd = n => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n };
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
const show = [];
const note = (what, k, r) => { const s = what + " " + k + " " + r; hash(s); if (show.length < 40 && rnd(97) === 0) show.push(s) };
// What the program changes between the calls. Each is undone some time later.
const undo = []; const def = (o, k, d) => { const was = Object.getOwnPropertyDescriptor(o, k); if (was && !was.configurable) return; Object.defineProperty(o, k, { configurable: true, ...d }); undo.push(() => { if (was) Object.defineProperty(o, k, was); else delete o[k] }) };
const places = [P.prototype, Q.prototype, Old.prototype, R.prototype, L.prototype, E2.prototype, Object.prototype, Error.prototype, Function.prototype, Map.prototype, String.prototype, Number.prototype, Date.prototype, RegExp.prototype, Symbol.prototype, Boolean.prototype, BigInt.prototype, P, Q];
const changes = [
  () => def(places[rnd(places.length)], ["x", "y", "w", "k1", "nope", "v"][rnd(6)], { value: "put" + rnd(9), writable: true, enumerable: false }),
  () => def(places[rnd(places.length)], ["x", "y", "w", "k1", "nope"][rnd(5)], { get() { return "getter" }, set(v) { count++ } }),
  () => def(places[rnd(places.length)], ["x", "y", "k3", "nope", S][rnd(5)], { value: "fixed", writable: false }),
  () => { if (undo.length) undo.pop()() }, () => { while (undo.length) undo.pop()() },
];
const settle = () => { while (undo.length) undo.pop()() };
const ups = [new P("np"), Old.prototype, null, { y: "np" }, Array.prototype];
const two = [(a, b) => a + b, (a, b) => a - b, (a, b) => a * b, (a, b) => a / b, (a, b) => a % b, (a, b) => a ** b, (a, b) => a & b, (a, b) => a | b, (a, b) => a ^ b, (a, b) => a << b, (a, b) => a >> b, (a, b) => a >>> b, (a, b) => a < b, (a, b) => a > b, (a, b) => a <= b, (a, b) => a >= b, (a, b) => a == b, (a, b) => a != b, (a, b) => a === b, (a, b) => a !== b, (a, b) => `${a}-${b}`, (a, b) => "" + a + b, (a, b) => a + "t" + b, (a, b) => a && b, (a, b) => a || b, (a, b) => a ?? b];
const one = [a => -a, a => +a, a => ~a, a => !a, a => typeof a, a => void a, a => a + 1, a => 1 + a, a => { a++; return a }, a => { let b = a; b--; return b }, a => `${a}`, a => a + "", a => String(a), a => a == null, a => a == 0, a => a < 5, a => a * 2, a => a | 0];
const grow = (l) => { let s = ""; for (const x of l) s += x; return s }, build = (l) => { let s = "["; for (const x of l) { s += x; s += "," } return s + "]" };
class V { constructor(v, h) { this.v = v; this.h = h } valueOf() { count++; return this.v } toString() { return "V" + this.v } [Symbol.toPrimitive](h) { hash(h); return this.v } }
class W { constructor(v) { this.v = v } valueOf() { return this.v } } class X { toString() { return "X" } }
const more = [i => new V(i), i => new V("s" + i), i => new W(i), i => new W(null), i => new X(), i => "12", i => " 7 ", i => "0x1f", i => "1e3", i => "-", i => 2 ** 31, i => -(2 ** 31), i => 2 ** 53, i => Infinity, i => 1e-7, i => 0.1, i => -5, i => 3n, i => -7n, i => 0n, i => "3", i => 2n ** 70n, i => i & 7, i => "z" + i, i => "abc", i => "abd", i => new Date(0)];
const all0 = [...kinds, ...more, ...more, ...more], nums = [1, 2, 2.5, 7, -3], texts = ["a", "b7", "", "zz"]; const nn = (a, b) => a * b + a - b, tt = (a, b) => a + b, nt = (a, b) => a + b;
for (let round = 0; round < 24; round++) {
  settle();
  const all = all0.map((f, i) => f(rnd(5) + i));
  for (let i = 0; i < 300; i++) {
    const a = all[rnd(all.length)], b = all[rnd(all.length)], f = rnd(two.length), g = rnd(one.length);
    if (typeof a === "function" || typeof b === "function" || a === globalThis || b === globalThis || a instanceof Date || b instanceof Date) continue;
    if (!(f === 5 && typeof a === "bigint") && !(f === 9 && typeof b === "bigint") && !(f === 10 && typeof b === "bigint")) note("two", f, attempt(two[f], a, b)); note("one", g, attempt(one[g], a)); if (i % 9 === 0) { const l = [a, b, i, "t"]; note("grow", "", attempt(grow, l) + attempt(build, l)) }
    if (i % 4 === 0) note("known", "", attempt(nn, nums[rnd(5)], nums[rnd(5)]) + attempt(tt, texts[rnd(4)], texts[rnd(4)]) + attempt(nt, nums[rnd(5)], texts[rnd(4)]));
    if (rnd(12) === 0) changes[rnd(changes.length)]();
  }
  if (round % 8 === 7) console.log(round, sum, count);
}
settle(); console.log(show.join("\n"));
