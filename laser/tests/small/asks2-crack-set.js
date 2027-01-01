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
// Object.seal of a typed array fails, but Node has changed its names by then, which the standard doesn't want. So that is left out.
const ups = [new P("np"), Old.prototype, null, { y: "np" }, Array.prototype];
const by = [(o, v) => { o.x = v }, (o, v) => { o.y = v }, (o, v) => { o.w = v }, (o, v) => { o.length = v }, (o, v) => { o.name = v }, (o, v) => { o.k1 = v }, (o, v) => { o.nope = v }, (o, v) => { o.v = v }, (o, v) => { o.lastIndex = v }, (o, v) => { o.z = v }, (o, v) => { o.message = v }, (o, v) => { o.x += v }, o => { o.x++ }, (o, v) => { o.fresh ??= v }];
const at = (o, k, v) => { o[k] = v }, put = (o, k, v) => { o[k] = v }, next = (o, v) => { o[o.length] = v }, add = (o, k) => { o[k]++ };
const inst = (o, v) => { o.x = v; return o.x }, list = (l, i, v) => { l[i] = v; return l.length }, vals = [1, 2.5, "t", null, undefined, true, { a: 1 }, [1], -0, NaN, 7n, S, 3, 4];
const seen = o => { if (o === null || typeof o !== "object" && typeof o !== "function") return tag(o); let s = tag(o); try { for (const k of Reflect.ownKeys(o)) { if (k === "stack" || k === "arguments" || k === "caller") continue; const d = Object.getOwnPropertyDescriptor(o, k); s += "|" + String(k) + ":" + (d.get || d.set ? "acc" : tag(d.value)) + (d.writable ? "w" : "") + (d.enumerable ? "e" : "") + (d.configurable ? "c" : "") } } catch (e) { s += "!" + e.name } return s };
for (let round = 0; round < 16; round++) {
  settle();
  const all = kinds.map((f, i) => f(rnd(5) + i)).filter(v => v !== globalThis && v !== Math && v !== JSON && v !== P && v !== Q && v !== Old && v !== Math.max);
  for (let i = 0; i < 260; i++) {
    const n = rnd(all.length), v = all[n], f = rnd(by.length), k = KEYS[rnd(KEYS.length)], x = vals[rnd(vals.length)];
    if (!(f === 3 && Array.isArray(v))) note("set", f, attempt(by[f], v, x));
    if (k !== 4294967294 && !(k === "length" && Array.isArray(v))) note("at", tag(k), attempt(at, v, k, x)); if (i % 3 === 0) note("put", i % 5, attempt(put, v, i % 5, x)); if (i % 7 === 0) note("next", "", attempt(next, v, x)); if (i % 11 === 0 && k !== "length") note("add", tag(k), attempt(add, v, k));
    if (i % 4 === 0) note("inst", "", attempt((j, v) => inst(j ? new P(1) : new Q(2), v), rnd(2), vals[rnd(3)]) + attempt(list, [1, 2, 3], rnd(5), vals[rnd(4)]) + attempt(list, ["a"], rnd(3), vals[rnd(4)]));
    note("now", n, seen(v));
    if (rnd(12) === 0) changes[rnd(changes.length)]();
    if (rnd(30) === 0) { const o = all[rnd(all.length)]; const w = rnd(4); if (w > 1 || !ArrayBuffer.isView(o)) try { [Object.freeze, Object.seal, Object.preventExtensions, o => Object.setPrototypeOf(o, ups[rnd(4)])][w](o) } catch (e) { hash("frozen " + e.name) } }
  }
  if (round % 8 === 7) console.log(round, sum, count);
}
settle(); console.log(show.join("\n"));
