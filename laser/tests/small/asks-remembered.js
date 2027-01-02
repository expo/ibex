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
// Each line asks the same question often enough to remember the answer, then one thing changes, and it is asked again.
class Base { constructor() { this.own = 1; } dee() { return "dee"; } } class Mid extends Base { constructor() { super(); this.two = 2; } mid() { return 1; } } class Top extends Mid { static fixed = 1; static make() { return new this(); } }
class Lone { constructor() { this.a = 1; } } class Err extends Error { } class Arr extends Array { } class Mp extends Map { }
const lit = () => ({ own: 1, two: 2 }), mid = { inMid: 1 }, low = Object.create(mid); low.inLow = 1;
const makers = { top: () => new Top(), base: () => new Base(), lone: () => new Lone(), lit, litFrozen: () => Object.freeze(lit()), topFrozen: () => Object.freeze(new Top()), made: () => Object.create(low), bare: () => Object.create(null), dict: () => { const d = {}; for (let i = 0; i < 20; i++) d["n" + i] = i; return d; }, list: () => [1, 2, 3], listX: () => { const l = [1]; l.extra = 1; return l; }, sub: () => Arr.from([1, 2]), fn: () => function f() { }, arrow: () => (x) => x, cls: () => Top, map: () => new Map(), mp: () => new Mp(), set: () => new Set(), u8: () => new Uint8Array(3), text: () => "text", number: () => 5, flag: () => true, big: () => 5n, symbol: () => sym, err: () => new Error("e"), err2: () => new Err("e"), date: () => new Date(0), re: () => /x/, args: () => (function () { return arguments; })(1), gen: () => (function* () { })(), prom: () => Promise.resolve(), box: () => new String("bx"), wm: () => new WeakMap(), dvw: () => new DataView(new ArrayBuffer(2)), buf: () => new ArrayBuffer(2) };
const protos = { Object: Object.prototype, Base: Base.prototype, Mid: Mid.prototype, Top: Top.prototype, Lone: Lone.prototype, mid, low, Array: Array.prototype, Arr: Arr.prototype, Function: Function.prototype, StaticBase: Base, Map: Map.prototype, Mp: Mp.prototype, Set: Set.prototype, Typed: Object.getPrototypeOf(Uint8Array.prototype), U8: Uint8Array.prototype, String: String.prototype, Number: Number.prototype, Boolean: Boolean.prototype, BigInt: BigInt.prototype, Symbol: Symbol.prototype, Error: Error.prototype, Err: Err.prototype, Date: Date.prototype, RegExp: RegExp.prototype, Generator: Object.getPrototypeOf(Object.getPrototypeOf((function* () { })())), Promise: Promise.prototype };
const kindsOf = [["add", (p) => { p.late = "added"; }], ["getter", (p) => { Object.defineProperty(p, "late", { get() { ran++; return typeof this; }, configurable: true }); }], ["getset", (p) => { Object.defineProperty(p, "late", { get() { ran++; return "g"; }, set(v) { ran++; }, configurable: true }); }], ["setter", (p) => { Object.defineProperty(p, "late", { set(v) { ran++; }, configurable: true }); }], ["ro", (p) => { Object.defineProperty(p, "late", { value: "ro", configurable: true }); }], ["method", (p) => { p.late = function () { return typeof this; }; }], ["undef", (p) => { p.late = undefined; }], ["index", (p) => { p[1] = "one above"; p[7] = "seven above"; }], ["indexget", (p) => { Object.defineProperty(p, 7, { get() { ran++; return "7g"; }, configurable: true }); }], ["sym", (p) => { p[sym2] = "symbol above"; }]];
const ask = { get: (o) => o.late, own: (o) => o.own, dee: (o) => typeof o.dee, inn: (o) => "late" in o, isTop: (o) => o instanceof Top, isBase: (o) => o instanceof Base, isObj: (o) => o instanceof Object, seven: (o) => o[7], one: (o) => o[1], key: (o, k) => o[k], symb: (o) => o[sym2], has7: (o) => 7 in o, call: (o) => o.late(), put: (o) => { o.late = 5; return Object.hasOwn(o, "late"); }, put7: (o) => { if (typeof o === "object" && !Array.isArray(o)) o[7] = 5; return Object.hasOwn(o, 7); }, hop: (o) => o.hasOwnProperty("late"), up: (o) => { o.own += 1; return o.own; } };
const late = ["la", "te"];
function all_(o, what) { let s = ""; for (const n in ask) { const r = tried(ask[n], o, n === "key" ? late.join("") : 0); s += r + ","; } return s; }
let first = {}; for (const m in makers) { for (let i = 0; i < 12; i++) first[m] = all_(makers[m]()); note(m, first[m]); }
let turn = 0; for (const p in protos) for (const [name, change] of kindsOf) {
  // Only some of the kinds each time, but all that this can matter for come up again and again.
  for (const m in makers) if ((turn++ % 3) === 0 || p === "Object") { const o = makers[m](), o2 = makers[m](); const a = all_(o); change(protos[p]); const b = all_(o2), c = all_(makers[m]()); delete protos[p].late; delete protos[p][1]; delete protos[p][7]; delete protos[p][sym2]; const d = all_(makers[m]()); note(p + name + m, (a === first[m] ? "" : "before " + a) + (b === first[m] ? "same" : b) + (c === b ? "" : " then " + c) + (d === first[m] ? "" : " after " + d)); } }
// The object itself: something of its own, another prototype, frozen, or a proxy above it.
const selves = [["accessor", (o) => Object.defineProperty(o, "own", { get() { ran++; return "own getter"; }, configurable: true })], ["late", (o) => { o.late = 9; }], ["gone", (o) => { delete o.own; }], ["proto", (o) => Object.setPrototypeOf(o, Lone.prototype)], ["none", (o) => Object.setPrototypeOf(o, null)], ["proxy", (o) => Object.setPrototypeOf(o, new Proxy({ late: 1 }, { get(t, k) { ran++; return k === "late" ? "from proxy" : t[k]; }, has(t, k) { ran++; return k === "late"; }, set(t, k, v, r) { ran++; return true; }, getPrototypeOf() { ran++; return Base.prototype; } }))], ["frozen", (o) => Object.freeze(o)], ["shut", (o) => Object.preventExtensions(o)], ["ro", (o) => Object.defineProperty(o, "late", { value: 3, configurable: true })]];
for (const m in makers) for (const [name, change] of selves) { if (m === "cls" || m === "text" || m === "number" || m === "flag" || m === "big" || m === "symbol") continue; const o = makers[m](); for (let i = 0; i < 3; i++) ask.get(o), ask.own(o), ask.isTop(o); let r = ""; try { change(o); } catch (e) { r = e.name; } note(name + m, r + all_(o)); note("after", all_(makers[m]()) === first[m] ? "same" : all_(makers[m]())); }
// Prototypes that change places.
const chain = [Base.prototype, Mid.prototype, Lone.prototype, mid, low, Arr.prototype, null, Object.prototype, Array.prototype, Function.prototype];
for (let i = 0; i < 160; i++) { const a = chain[chance(6)], b = chain[chance(chain.length)]; let r = "ok"; try { Object.setPrototypeOf(a, b); } catch (e) { r = e.name; } for (const m of ["top", "base", "lone", "made", "sub", "list"]) r += "|" + all_(makers[m]()); note("chain" + i, r); }
flush(); console.log(total, sum);
