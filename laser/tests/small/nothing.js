"use strict";
// Places that have remembered something about objects of every kind get `undefined` and `null`, which have no properties.
class A { get g() { return "getter" } m() { return "method" } } class B extends A { constructor() { super(); this.own = 1 } }
const wide = {}; for (let i = 0; i < 40; i++) wide["k" + i] = i; const above = Object.create({ m: "above", g: 5 }); above.own = 2; const gone = { own: 1, x: 2 }; delete gone.x;
const kinds = [{ own: 1 }, wide, above, gone, new B, [1], "text", () => 1, function () {}, Math.max, Array, Math, JSON, globalThis, new Map, new Uint8Array(2), /x/, 5, true, Symbol("s"), 1n, new Date(0), Object.create(null), new Proxy({}, {})];
const reads = { own: (o) => o.own, m: (o) => o.m, g: (o) => o.g, call: (o) => o.call, toString: (o) => o.toString, length: (o) => o.length, isArray: (o) => o.isArray, max: (o) => o.max, absent: (o) => o.absent, constructor: (o) => o.constructor, k3: (o) => o.k3, byteLength: (o) => o.byteLength, lastIndex: (o) => o.lastIndex, name: (o) => o.name };
const calls = { m: (o) => o.m(), toString: (o) => typeof o.toString(), max: (o) => o.max(1, 2), call: (o) => o.call(null) };
const say = (f, x) => { try { const y = f(x); return typeof y === "function" ? "function" : typeof y } catch (e) { return e.constructor.name + (x == null ? " " + e.message : "") } };
for (const table of [reads, calls]) for (const [n, f] of Object.entries(table)) {
  const got = []; for (const k of kinds) { const a = say(f, k), b = say(f, k); got.push(a === b ? a : a + "/" + b, say(f, undefined) === say(f, undefined) ? "" : "!"); if (!say(f, undefined).startsWith("TypeError Cannot read properties of undefined (reading '" + n + "')") || !say(f, null).startsWith("TypeError Cannot read properties of null (reading '" + n + "')")) got.push("WRONG after " + typeof k) }
  console.log(n, got.join(" "), "|", say(f, undefined), "|", say(f, null));
}
const write = (o, v) => { o.own = v; return o.own }; for (const k of kinds.slice(0, 5)) { write(k, 3); for (const x of [undefined, null]) try { console.log("wrote", write(x, 4)) } catch (e) { console.log(e.message) } }
