// What an object becomes for == and +: its own functions, those of its class, of what is above it, and the built-in ones, with changes in between
"use strict";
let ran = 0; const hat = { v: 0 }; function any(x) { hat.v = x; return hat.v; }
function say(x) { return typeof x === "string" ? "'" + x + "'" : typeof x === "symbol" ? "sym" : typeof x === "bigint" ? x + "n" : Object.is(x, -0) ? "-0" : x !== null && typeof x === "object" ? "ob" : typeof x === "function" ? "fn" : String(x); }
function tried(f, a, b) { const n = ran; let r; try { r = say(f(a, b)); } catch (e) { r = e instanceof Error ? e.name : "thrown " + say(e); } return r + (ran === n ? "" : "*" + (ran - n)); }
const eq = (a, b) => a == b, ne = (a, b) => a != b, plus = (a, b) => a + b, more = (a, b) => { let s = a; s += b; s += b; return s; }, less = (a, b) => a < b, minus = (a, b) => a - b, inText = (a, b) => `${a}|${b}`;
class P { constructor(x) { this.x = x; } } class Q extends P { constructor() { super(2); this.y = "y"; } }
class V { constructor() { this.n = 5; } valueOf() { ran++; return this.n; } } class T { constructor() { this.n = 6; } toString() { ran++; return "T" + this.n; } }
class W extends V { toString() { ran++; return "never"; } } class M { constructor() { this.a = 1; } [Symbol.toPrimitive](hint) { ran++; return hint; } }
class G { constructor() { this.a = 1; } get [Symbol.toStringTag]() { ran++; return "tagged"; } } class N { constructor() { this.a = 1; } } class E2 extends Error { constructor(m) { super(m); this.q = 1; } }
class L extends Array { } class D extends Map { } class O { constructor() { this.valueOf = 3; } } class Late { constructor() { this.k = 1; } }
const proto = { inherited: 1 }, heir = Object.create(proto), bare = Object.create(null); bare.a = 1; heir.own = 2;
const make = [() => ({}), () => ({ a: 1, b: "b" }), () => new P(1), () => new Q(), () => new V(), () => new T(), () => new W(), () => new M(), () => new G(), () => new N(), () => heir, () => bare, () => new E2("bad"), () => new L(), () => new D(), () => new O(),
	() => ({ valueOf: null }), () => ({ toString: null }), () => ({ valueOf() { ran++; return {}; } }), () => ({ valueOf() { ran++; return "seven"; } }), () => ({ toString() { ran++; return 7; } }), () => ({ toString() { ran++; return {}; }, valueOf: undefined }),
	() => ({ get valueOf() { ran++; return () => 8; } }), () => ({ get toString() { ran++; return () => "got"; } }), () => ({ [Symbol.toPrimitive]: undefined }), () => ({ [Symbol.toPrimitive]: null, a: 1 }), () => ({ [Symbol.toPrimitive]: 5 }), () => ({ [Symbol.toPrimitive]() { ran++; throw 1; } }),
	() => ({ [Symbol.toStringTag]: "Tag" }), () => ({ [Symbol.toStringTag]: 5 }), () => ({ get [Symbol.toStringTag]() { ran++; return "late"; } }), () => ({ [Symbol.toStringTag]: "" }), () => [1, 2], () => [], () => [[]], () => new Date(NaN), () => /a/g, () => new Map(), () => new Set([1]),
	() => new Number(5), () => new String("[object Object]"), () => new Boolean(false), () => Object(1n), () => Object(Symbol("s")), () => Math, () => JSON, () => new Error("e"), () => (function () { return arguments; })(1), () => Object.freeze({ a: 1 }), () => Object.freeze(new P(3)), () => Object.freeze({ toString() { ran++; return "cold"; } }),
	() => Object.create(new P(4)), () => Object.create({ toString() { ran++; return "from above"; } }), () => Object.create(Object.create({ valueOf() { ran++; return 9; } })), () => new Proxy({}, { get(t, k) { ran++; return t[k]; } }), () => (function* () { })(), () => Promise.resolve(1), () => new Uint8Array(2), () => new WeakMap(),
	() => { const o = new P(1); o.toString = () => { ran++; return "put on"; }; return o; }, () => { const o = new P(1); delete o.x; return o; }, () => { const o = {}; for (let i = 0; i < 40; i++) o["k" + i] = i; return o; }, () => { const o = {}; for (let i = 0; i < 40; i++) o["k" + i] = i; o.valueOf = () => { ran++; return 11; }; return o; },
	() => ({ __proto__: { [Symbol.toPrimitive]() { ran++; return "far"; } }, a: 1 }), () => ({ valueOf: Object.prototype.valueOf, toString: Object.prototype.toString }), () => ({ valueOf: Object.prototype.toString }), () => ({ toString: Object.prototype.valueOf }), () => ({ toString: Array.prototype.toString, length: 0 }), () => ({ toString: Function.prototype.toString })];
const others = [0, 1, NaN, -0, "", "[object Object]", "[object Object]1", "[object Array]", "x", "7", null, undefined, true, false, 5n, Symbol("s"), "a text that is longer than the others are here", "[object Tag]", "ünï"];
const does = { eq, ne, plus, more, less, minus, inText };
function round(name) {
	for (const how in does) {
		const f = does[how]; let out = "";
		make.forEach((m, i) => { const o = any(m()); let l = ""; for (const x of others) l += " " + tried(f, o, x) + " " + tried(f, x, o); l += " " + tried(f, o, any(make[(i * 7 + 3) % make.length]())) + " " + tried(f, o, o); let h = 0; for (let j = 0; j < l.length; j++) h = (Math.imul(h, 31) + l.charCodeAt(j)) | 0; console.log(name, how, i, h, l.slice(0, 260)); });
	}
}
round("first"); round("again");
// Each of these is seen by objects that have been asked before. None touches what is built in.
P.prototype.toString = function () { ran++; return "P now " + this.x; }; round("a class gets toString");
delete P.prototype.toString; round("and loses it");
Object.defineProperty(P.prototype, Symbol.toStringTag, { get() { ran++; return "PP"; }, configurable: true }); round("a tag"); delete P.prototype[Symbol.toStringTag];
P.prototype[Symbol.toPrimitive] = () => { ran++; return 12; }; round("toPrimitive"); P.prototype[Symbol.toPrimitive] = undefined; round("undefined");
proto.valueOf = () => { ran++; return 13; }; round("above one"); proto.valueOf = Object.prototype.valueOf; round("the usual one again"); Object.setPrototypeOf(heir, null); round("without any"); Object.setPrototypeOf(heir, proto); round("with it again");
E2.prototype.toString = Object.prototype.toString; round("an error with the text of objects");
const late = any(new Late()); for (let i = 0; i < 50; i++) if (!eq(late, "[object Object]") || plus(late, i) !== "[object Object]" + i) console.log("wrong", i);
Late.prototype.valueOf = () => { ran++; return i; }; let i = 3; console.log(eq(late, 3), plus(late, 1), ran);
// What is built in changes at last. From here on the interpreter goes on alone
Object.prototype.toString = function () { ran++; return "mine"; }; round("the built-in one");
