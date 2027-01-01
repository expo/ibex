// What all of these share: values of every kind, chance with a seed, and a way to say what came out that runs nothing of the program.
let seed = 12345; const chance = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff; return (seed >>> 8) % n; };
let ran = 0; const names = new Map(); let count = 0;
const call = (name, o) => { names.set(o, name); return o; };
const str = JSON.stringify;
function say(x) { switch (typeof x) {
  case "string": if (/native code|=>|\) \{|class |function/.test(x)) return "source"; return x.length > 40 ? "'" + x.slice(0, 20) + ".." + x.length : "'" + x + "'";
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
// Calls of everything with every number of arguments, methods of every kind, call, apply, bind, spread, new.
const c0 = (f) => f(), c1 = (f, a) => f(a), c2 = (f, a, b) => f(a, b), c5 = (f, a, b) => f(a, b, a, b, a), cs = (f, a) => f(...a), n0 = (f) => typeof new f(), n1 = (f, a) => typeof new f(a), opt = (f, a) => f?.(a);
const cc = (f, a, b) => f.call(a, b), ca = (f, a, b) => f.apply(a, b), cb = (f, a, b) => f.bind(a, b)(1), ra = (f, a, b) => Reflect.apply(f, a, b), m0 = (o, k) => o[k](), m1 = (o, k, a) => o[k](a);
const ms = { m: (o, a) => o.m(a), toString: (o) => o.toString(), valueOf: (o) => o.valueOf(), push: (o, a) => o.push(a), slice: (o, a) => o.slice(a), indexOf: (o, a) => o.indexOf(a), get: (o, a) => o.get(a), has: (o, a) => o.has(a), at: (o, a) => o.at(a), concat: (o, a) => o.concat(a), hasOwnProperty: (o, a) => o.hasOwnProperty(a), isPrototypeOf: (o, a) => o.isPrototypeOf(a), max: (o, a) => o.max(a, 1), charCodeAt: (o, a) => o.charCodeAt(a), map: (o, a) => o.map((x) => x), next: (o) => typeof o.next(), join: (o) => o.join("+"), includes: (o, a) => o.includes(a), test: (o, a) => o.test(a), toFixed: (o, a) => o.toFixed(1), none: (o) => o.none(), sort: (o) => o.sort(), keys: (o, a) => typeof o.keys(a), pop: (o) => o.pop() };
function counts() { return arguments.length; } function me() { return this; } function strictMe() { "use strict"; return this; } function throws(a) { throw a; } const gens = function* (a) { yield a; }; async function later(a) { return a; }
class Sup { constructor(a) { this.a = a; } who() { return "sup"; } get acc() { ran++; return () => "from acc"; } } class Sub extends Sup { constructor(...r) { super(...r); } who() { return super.who() + "sub"; } say() { return super.acc(); } }
class Lists extends Array { } class Fn2 extends Function { }
const fs = [plain, arrow, bound, counts, me, strictMe, throws, gens, later, A, Sub, Lists, Math.max, Math.min, Math.floor, Array.isArray, String, Number, Boolean, Object, Array, Symbol, BigInt, Date.UTC, Object.keys, Object.create, Object.is, String.fromCharCode, parseInt, isNaN, "".slice, [].push, [].concat, {}.toString, {}.hasOwnProperty, Function.prototype, Function.prototype.call, Function.prototype.apply, Function.prototype.bind, fproxy, new Proxy(plain, { apply(t, th, a) { ran++; return a.length; } }), plain.bind(1, 2, 3).bind(4, 5), Math.max.bind(null, 3), counts.bind(0, ...ints), A.bind(null), Reflect.apply, Reflect.get, Reflect.has, JSON.stringify, Map, Promise, u8.subarray, RegExp, Error, /x/, 5, null, undefined, "f", sym, {}, me.call.bind(me, 7), encodeURIComponent, [].map, [].includes, Object.getPrototypeOf, Reflect.ownKeys, Object.assign, new Map([[1, 5]]).get, "".charCodeAt, Symbol.for, [].at, "".at, Object.freeze];
const lists = [[], [1], [1, 2], ["a", { x: 1 }, 3], [undefined], [, 1], ints, doubles, new Array(12).fill(3), u8, "abc", args, { length: 2, 0: "p", 1: "q" }, new Set([1, 2]), null, undefined, 5, new Proxy([1, 2], {}), { get length() { ran++; return 1; } }];
const safe = (f, a) => !(f === Object.freeze || f === Object.assign || f === [].push || f === Reflect.apply && false) || a === null || typeof a !== "object" && typeof a !== "function"; const few = [0, 1, -0, 1.5, NaN, "a", "x", "", true, null, undefined, 10n, sym, call("a2", new A()), call("i2", [3, 1, 2]), call("e2", {}), call("p2", Object.assign((x) => x, { toString: () => "text of p2" }))];
for (const o of [new Sub(1, 2), new Lists(3), Object.create(ints)]) names.set(o, "s" + names.size), few.push(o);
const pick = () => few[chance(few.length)];
for (let round = 0; round < 420; round++) { let i, a, b;
  if (round % 40 === 39) { Object.prototype.m = round % 80 === 39 ? function (z) { return z; } : { get m() { } }; } if (round % 40 === 5) delete Object.prototype.m;
  if (round === 200) { const old = Array.prototype.push; Array.prototype.push = function (...r) { ran++; return old.apply(this, r); }; } if (round === 230) { const at = Array.prototype[Symbol.iterator]; Array.prototype[Symbol.iterator] = function () { ran++; return at.call(this); }; } if (round === 300) { const { apply } = Reflect; Function.prototype.call = function (t, ...r) { ran++; return apply(this, t, r); }; }
  for (const [n, f] of [["c0", c0], ["c1", c1], ["c2", c2], ["c5", c5], ["opt", opt]]) { i = chance(fs.length); a = pick(); if (!safe(fs[i], a)) continue; note(n + " " + i, tried(f, fs[i], a, pick())); }
  for (const [n, f] of [["n0", n0], ["n1", n1]]) { i = chance(fs.length); a = pick(); note(n + " " + i, tried(f, fs[i], a)); }
  for (const [n, f] of [["cc", cc], ["cb", cb]]) { i = chance(fs.length); a = pick(); b = pick(); if (!safe(fs[i], a) || !safe(fs[i], b)) continue; note(n + " " + i, tried(f, fs[i], a, b)); }
  for (const [n, f] of [["ca", ca], ["ra", ra]]) { i = chance(fs.length); a = pick(); b = chance(lists.length); if (!safe(fs[i], a) || fs[i] === Object.freeze) continue; note(n + " " + i + " " + b, tried(f, fs[i], a, lists[b])); }
  i = chance(fs.length); b = chance(lists.length); if (fs[i] !== Object.freeze && fs[i] !== Object.assign) note("cs " + i + " " + b, tried(cs, fs[i], lists[b]));
  for (const n in ms) { i = chance(all.length); if (all[i] === args || all[i] === Array.prototype && (n === "push" || n === "pop" || n === "sort") || (n === "sort" || n === "pop") && chance(2)) continue; a = pick(); note(n + " " + i, tried(ms[n], all[i], a)); }
  for (let j = 0; j < 5; j++) { i = chance(all.length); a = ["m", "sm", "toString", "at", sym, Symbol.iterator, 0, "x", "g"][chance(9)]; if (a === Symbol.iterator && all[i] === Symbol) continue; note(String(a) + "()" + i, tried(j & 1 ? m0 : m1, all[i], a, pick())); }
  const s = new Sub(round); note("super", s.who() + s.say() + s.a); }
flush(); console.log(total, sum);
