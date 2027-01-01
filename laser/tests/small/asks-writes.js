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
// Writing, deleting, private names and forms that change while a line remembers them.
const put = { x: (o, v) => { o.x = v; }, y: (o, v) => { o.y = v; }, late: (o, v) => { o.late = v; }, length: (o, v) => { o.length = v; }, g: (o, v) => { o.g = v; }, up: (o, v) => { o.up = v; }, only: (o, v) => { o.only = v; }, wonly: (o, v) => { o.wonly = v; }, name: (o, v) => { o.name = v; }, lastIndex: (o, v) => { o.lastIndex = v; }, message: (o, v) => { o.message = v; } };
const del = { x: (o) => delete o.x, late: (o) => delete o.late, length: (o) => delete o.length, name: (o) => delete o.name };
const at = (o, k, v) => { o[k] = v; return o[k]; }, atInt = (o, k, v) => { o[k | 0] = v; return o[k | 0]; }, gone = (o, k) => delete o[k], more = (o, k) => { o[k] += 1; return o[k]; }, up = (o) => ++o.x, upk = (o, k) => o[k]++;
class P { #p = 1; #q; static #s = 2; #m() { return "pm"; } get #g() { ran++; return this.#q; } set #g(v) { ran++; this.#q = v; } static get(o) { return o.#p; } static set(o, v) { o.#p = v; return o.#p; } static has(o) { return #p in o; } static call(o) { return o.#m(); } static acc(o, v) { o.#g = v; return o.#g; } static s(o) { return o.#s; } }
class Q extends P { x = 1; }
const make = [() => ({}), () => ({ x: 1 }), () => ({ x: 1, y: 2, z: 3 }), () => [], () => [1, 2, 3], () => [1.5, "a", , 4], () => new A(), () => new B(), () => Object.freeze({ x: 1, y: 2 }), () => Object.seal({ x: 1 }), () => Object.preventExtensions({ y: 1 }), () => Object.freeze([1, 2]), () => { const d = {}; for (let i = 0; i < 30; i++) d["q" + i] = i; delete d.q1; return d; }, () => Object.create(null), () => Object.create({ x: 1, get up() { ran++; return 5; }, set up(v) { ran++; } }), () => Object.create(Object.freeze({ x: 1, late: 2, 0: 1 })),
  () => function f(a, b) { }, () => (a) => a, () => class K { static x = 1; }, () => new Uint8Array(4), () => new Float64Array(2), () => new BigInt64Array(2), () => new Map([[1, 2]]), () => /x/g, () => new Error("m"), () => new Date(0), () => new String("abc"), () => new Number(1), () => new P(), () => new Q(), () => (function () { return arguments; })(1, 2), () => new Proxy({}, { set(t, k, v) { ran++; t[k] = v; return k !== "late"; }, deleteProperty(t, k) { ran++; return k !== "x" && delete t[k]; }, defineProperty(t, k, d) { ran++; return Reflect.defineProperty(t, k, d); } }), () => new Proxy([1, 2], {}), () => { const a = [1, 2]; a.x = 1; return a; }, () => { const a = [1, 2, 3]; Object.defineProperty(a, 1, { value: 9, writable: false, configurable: true }); return a; }, () => { const a = [1]; Object.defineProperty(a, "length", { writable: false }); return a; }, () => ({ get x() { ran++; return 1; }, set x(v) { ran++; } }), () => ({ get x() { ran++; return 1; } }),
  () => 5, () => "text", () => true, () => null, () => undefined, () => sym, () => 5n];
const keys = [0, 1, 2, 3, 5, 100, -1, -0, 1.5, NaN, 2 ** 32, 4294967294, "0", "1", "01", "x", "y", "late", "length", "q1", "q5", "name", sym, Symbol.iterator, null, true, "__proto__", { toString() { ran++; return "x"; } }, "Infinity", "-0", "4294967295"];
const vals = [0, 1, -0, 1.5, NaN, 255, 256, -1, 2 ** 40, "s", "7", null, undefined, true, 3n, sym, { x: 1 }, [], { valueOf() { ran++; return 6; } }];
const show = (o) => { if (o === null || typeof o !== "object" && typeof o !== "function") return ""; let s = ""; for (const k of Reflect.ownKeys(o)) { if (k === "stack") continue; const d = Reflect.getOwnPropertyDescriptor(o, k); s += String(k) + (d.writable ? "w" : "") + (d.enumerable ? "e" : "") + (d.configurable ? "c" : "") + ("value" in d ? say(d.value) : "acc") + ","; if (s.length > 300) break; } return s; };
const objs = [], from = []; for (let i = 0; i < make.length; i++) { objs.push(make[i]()); from.push(i); }
const PP = [Object.prototype, Array.prototype, A.prototype, Function.prototype, Object.getPrototypeOf(Uint8Array.prototype), Number.prototype, String.prototype];
const undo = () => { for (const p of PP) for (const k of ["late", "x", "0", "5", "y", sym]) delete p[k]; };
const changes = [undo, undo, () => { Object.defineProperty(PP[chance(PP.length)], ["late", "x", "5"][chance(3)], { set(v) { ran++; }, get() { ran++; return "g"; }, configurable: true }); },
  () => { Object.defineProperty(PP[chance(PP.length)], ["late", "x", "5"][chance(3)], { value: "ro", writable: false, configurable: true }); }, () => { PP[chance(PP.length)][["late", "x", "0", "y"][chance(4)]] = "simple"; },
  () => { const o = objs[chance(objs.length)]; if (o !== null && typeof o === "object" && !ArrayBuffer.isView(o)) Object.freeze(o); }, () => { const o = objs[chance(objs.length)]; if (o !== null && typeof o === "object") Object.preventExtensions(o); }];
for (let round = 0; round < 260; round++) {
  if (round % 4 === 3) { try { changes[chance(changes.length)](); } catch (e) { note("change", e.name); } }
  for (let j = 0; j < 6; j++) { const i = chance(make.length); try { objs[i] = make[i](); } catch (e) { note("make" + i, e.name); } }
  for (const n in put) { const i = chance(objs.length), v = n === "length" && Array.isArray(objs[i]) ? chance(6) : vals[chance(vals.length)]; note(n + " " + i, tried(put[n], objs[i], v)); if (chance(3) === 0) note("now " + i, show(objs[i])); }
  for (const n in del) { const i = chance(objs.length); note("del " + n + i, tried(del[n], objs[i])); }
  for (let j = 0; j < 24; j++) { const i = chance(objs.length), k = chance(keys.length), v = chance(vals.length); note(i + "[" + k + "]=" + v, tried(at, objs[i], keys[k], vals[v])); if (chance(5) === 0) note("now " + i, show(objs[i])); }
  for (let j = 0; j < 8; j++) { const i = chance(objs.length), k = chance(6), v = chance(vals.length); note(i + "[|" + k + "]=" + v, tried(atInt, objs[i], keys[k], vals[v])); }
  for (let j = 0; j < 8; j++) { const i = chance(objs.length), k = chance(keys.length); note("gone " + i + " " + k, tried(gone, objs[i], keys[k])); note("more " + i + " " + k, tried(more, objs[i], keys[k])); note("upk" + i + k, tried(upk, objs[i], keys[k])); }
  for (let j = 0; j < 3; j++) { const i = chance(objs.length); note("up" + i, tried(up, objs[i])); }
  for (const n of ["get", "set", "has", "call", "acc", "s"]) { const i = chance(4) ? 28 + chance(2) : chance(objs.length); note("#" + n + i, tried(P[n], objs[i], j_(round))); }
}
function j_(r) { return r * 3; }
undo(); flush(); console.log(total, sum);
