// What all of these share: values of every kind, chance with a seed, and a way to say what came out that runs nothing of the program.
let seed = 12345; const chance = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff; return (seed >>> 8) % n; };
let ran = 0; const names = new Map(); let count = 0;
const call = (name, o) => { names.set(o, name); return o; };
const str = JSON.stringify;
function say(x) { switch (typeof x) {
  case "string": if (/native code|=>|\) \{|^class /.test(x)) return "source"; return x.length > 40 ? "'" + x.slice(0, 20) + ".." + x.length : "'" + x + "'";
  case "number": return Object.is(x, -0) ? "-0" : "" + x; case "bigint": return x + "n"; case "undefined": return "u"; case "boolean": return x ? "T" : "F";
  case "symbol": return "S(" + x.description + ")"; }
  if (x === null) return "null"; const n = names.get(x); if (n) return n; if (Array.isArray(x)) return "[" + x.length + "]"; return typeof x === "function" ? "fn" : "ob"; }
function tried(f, a, b, c) { const before = ran; let r; try { r = say(f(a, b, c)); } catch (e) { r = e instanceof Error ? e.name : "thrown " + say(e); } return ran === before ? r : r + "*" + (ran - before); }
class A { constructor() { this.x = 1; this.y = "why"; } m(a) { return a === undefined ? this : a; } get g() { ran++; return this === undefined ? 0 : 77; } set g(v) { ran++; } static st = 5; static sm() { return this === A; } }
class B extends A { constructor() { super(); this.z = 3; } m(a, b) { return b; } }
class E2 extends Error { constructor(m) { super(m); this.x = "own"; } }
const sym = Symbol("sym"), sym2 = Symbol("sym2");
const frozen = Object.freeze({ x: 10, y: 11, 0: "zero" }), sealed = Object.seal({ x: 20, length: 4 });
const dict = {}; for (let i = 0; i < 40; i++) dict["k" + i] = i; dict.x = "dict"; delete dict.k3; dict[7] = "seven";
const bare = Object.create(null); bare.x = "bare"; bare[1] = 1;
const getter = { get x() { ran++; return "got"; }, set x(v) { ran++; }, get only() { ran++; return 1; }, set wonly(v) { ran++; } };
const above = Object.create({ x: "above", get up() { ran++; return this === above; }, set up(v) { ran++; }, 2: "two above", m() { return 9; } });
const sparse = [1, , 3]; sparse.x = "on a list"; const holes = [, , 5]; const far = []; far[5000] = 1; far.length = 6000;
const arr = [1, "two", { x: 3 }, null, undefined, -0, 1.5], ints = [1, 2, 3, 4], doubles = [1.5, 2.5, NaN];
const proxy = new Proxy({ x: "behind" }, { get(t, k, r) { ran++; return k === "x" ? 5 : Reflect.get(t, k, r); }, has(t, k) { ran++; return k in t; }, set(t, k, v) { ran++; t[k] = v; return true; }, deleteProperty(t, k) { ran++; return delete t[k]; } });
const open = new Proxy([1, 2, 3], {}); const fproxy = new Proxy(function f(a) { return a; }, {});
function plain(a, b) { return b === undefined ? a : b; } plain.x = "on a function"; const arrow = (a) => a; const bound = plain.bind(null, 41);
const dv = new DataView(new ArrayBuffer(8)); const u8 = new Uint8Array([1, 2, 255]), f64 = new Float64Array([1.5, -0, NaN]), b64 = new BigInt64Array(2);
const re = /a(b)?/g; re.x = 1; const date = new Date(5); const err = new E2("bad"); const args = (function () { return arguments; })(1, 2, 3);
const num = new Number(5), text = new String("text"), flag = new Boolean(false);
const all = [0, 1, -0, 1.5, NaN, -1, 2 ** 31, 2 ** 53, true, false, null, undefined, "", "a", "a longer text of some characters", "7", "x", 10n, -3n, 2n ** 70n, sym, Symbol.iterator,
  call("a", new A()), call("b", new B()), call("frozen", frozen), call("sealed", sealed), call("dict", dict), call("bare", bare), call("getter", getter), call("above", above), call("sparse", sparse), call("holes", holes), call("far", far), call("arr", arr),
  call("ints", ints), call("doubles", doubles), call("proxy", proxy), call("open", open), call("fproxy", fproxy), call("plain", plain), call("arrow", arrow), call("bound", bound), call("A", A), call("B", B), call("max", Math.max), call("push", Array.prototype.push),
  call("dv", dv), call("u8", u8), call("f64", f64), call("b64", b64), call("re", re), call("date", date), call("err", err), call("args", args), call("num", num), call("text", text), call("flag", flag), call("map", new Map([[1, 2]])), call("set", new Set([1])),
  call("Math", Math), call("JSON", JSON), call("Array", Array), call("Object", Object), call("Symbol", Symbol), call("OP", Object.prototype), call("AP", Array.prototype), call("SP", String.prototype), call("FP", Function.prototype), call("gen", (function* () { yield 1; })()), call("prom", Promise.resolve(1)), call("weak", new WeakMap()), call("Proxy", Proxy)];
let sum = 0, total = 0, lines = "", held = 0;
function note(what, r) { total++; const s = what + "=" + r; for (let i = 0; i < s.length; i++) sum = (Math.imul(sum, 31) + s.charCodeAt(i)) | 0; lines += " " + s; if (++held === 12) flush(); }
function flush() { console.log(sum + lines); lines = ""; held = 0; }
// One line each that meets every kind, in random order, with changes above between.
const gets = { x: (o) => o.x, y: (o) => o.y, g: (o) => o.g, up: (o) => o.up, m: (o) => typeof o.m, length: (o) => o.length, name: (o) => o.name, message: (o) => o.message, only: (o) => o.only, wonly: (o) => o.wonly, none: (o) => o.none, st: (o) => o.st, size: (o) => o.size, constructor: (o) => typeof o.constructor, toString: (o) => typeof o.toString, prototype: (o) => typeof o.prototype, lastIndex: (o) => o.lastIndex, __proto__: (o) => typeof o.__proto__, description: (o) => o.description, late: (o) => o.late, push: (o) => typeof o.push, byteLength: (o) => o.byteLength, stack: (o) => typeof o.stack, source: (o) => o.source, valueOf: (o) => typeof o.valueOf, call: (o) => typeof o.call, callee: (o) => o === args ? 0 : typeof o.callee };
const maybe = { x: (o) => o?.x, late: (o) => o?.late, deep: (o) => o?.x?.y?.z };
const at = (o, k) => o[k], atInt = (o, k) => o[k | 0], has = (k, o) => k in o, len = (o) => o.length;
const keys = [0, 1, 2, 3, 7, -1, -0, 1.5, NaN, 2 ** 32, 2 ** 31, 4294967294, 5000, "0", "1", "01", "-0", "x", "y", "k5", "k3", "length", "late", "none", "up", "7", "name", sym, Symbol.iterator, Symbol.toStringTag, true, null, undefined, 1n, "constructor", "__proto__", { toString() { ran++; return "x"; } }, [1], Infinity, "Infinity", "NaN", "1.5", "4294967295", "4294967294", "-1", "9007199254740993"];
const P = [Object.prototype, Array.prototype, A.prototype, B.prototype, Function.prototype, String.prototype, Number.prototype, Object.getPrototypeOf(above), Error.prototype, Symbol.prototype, Boolean.prototype, Object.getPrototypeOf(Uint8Array.prototype)];
const named = ["late", "x", "none", "y", "0", "7", "5000", "deep", sym];
const changes = [
  () => { P[chance(P.length)][named[chance(named.length)]] = chance(100); },
  () => { delete P[chance(P.length)][named[chance(named.length)]]; }, () => { for (const p of P) for (const n of named) delete p[n]; A.prototype.y = "proto y"; },
  () => { const p = P[chance(P.length)], n = named[chance(3)]; Object.defineProperty(p, n, { get() { ran++; return "from a getter"; }, configurable: true }); },
  () => { const p = P[chance(P.length)], n = named[chance(3)]; Object.defineProperty(p, n, { set(v) { ran++; }, configurable: true }); },
  () => { const p = P[chance(P.length)], n = named[chance(3)]; Object.defineProperty(p, n, { value: "stays", writable: false, configurable: true }); },
  () => { Object.setPrototypeOf(above, chance(2) ? A.prototype : { x: "another", up: 1 }); }, () => { Object.setPrototypeOf(B.prototype, chance(2) ? A.prototype : { m: 5, late: "above B" }); },
  () => { all[22] = call("a", new A()); all[23] = call("b", new B()); }, () => { delete dict.x; dict["k" + chance(60)] = chance(9); }, () => { dict.x = chance(5); dict.length = 3; }];
for (let round = 0; round < 260; round++) {
  if (round % 3 === 0) changes[chance(changes.length)]();
  for (const n in gets) { const i = chance(all.length); note(n + " " + i, tried(gets[n], all[i])); }
  for (const n in maybe) { const i = chance(all.length); note("?" + n + i, tried(maybe[n], all[i])); }
  for (let j = 0; j < 40; j++) { const i = chance(all.length), k = chance(keys.length); note(i + "[" + k + "]", tried(at, all[i], keys[k])); }
  for (let j = 0; j < 12; j++) { const i = chance(all.length), k = chance(14); note(i + "[|" + k + "]", tried(atInt, all[i], keys[k])); }
  for (let j = 0; j < 20; j++) { const i = chance(all.length), k = chance(keys.length); note(k + " in " + i, tried(has, keys[k], all[i])); }
  for (let j = 0; j < 6; j++) { const i = chance(all.length); note("len " + i, tried(len, all[i])); }
}
flush(); console.log(total, sum);
