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
// Values that only this call has, while what it runs makes garbage. Without somebody who holds them, something else stands there afterwards.
const junk = (n) => { let s = 0; for (let i = 0; i < n; i++) { const o = { a: [i, i + 1], t: "junk " + i }; s += o.a[1] + o.t.length; } return s; };
let k = 0; const fresh = () => ({ mark: ++k, l: [k, "text " + k] }), see = (o) => o === undefined || o === null ? "u" : !o.l ? "no" : o.mark + ":" + o.l[0] + o.l[1];
const f1 = (a) => { junk(3); return see(a); }, f3 = function (a, b, c) { junk(3); return see(this) + see(a) + see(b) + see(c); }, fr = function (...r) { junk(2); return r.map(see).join(); };
const makes = () => { junk(2); return (a, b) => { junk(2); return see(a) + see(b); }; }, bnd = () => f3.bind(fresh(), fresh());
const c1 = (f, a) => f(a), c2 = (f, a, b) => f(a, b), c3 = (f, t, a, b, c) => f.call(t, a, b, c), ap = (f, t, l) => f.apply(t, l), rap = (f, t, l) => Reflect.apply(f, t, l), sp = (f, l) => f(...l), m1 = (o, n, a) => o[n](a), mm = (o, a, b) => o.run(a, b), g = (o) => o.lazy, s = (o, v) => { o.lazy = v; }, nw = (C, a) => new C(a), add = (a, b) => a + b, cmp = (a, b) => a < b, cat = (a, b, c) => `${a}/${b}/${c}`, ge = (o, k) => o[k], se = (o, k, v) => { o[k] = v; }, own = (o, k) => k in o, is = (o, c) => o instanceof c;
class C { constructor(a) { junk(2); this.v = fresh(); this.a = a; } get lazy() { junk(3); return see(this.v) + see(this.a); } set lazy(v) { junk(3); this.v = v; } run(a, b) { junk(3); return see(this.v) + see(a) + see(b); } static [Symbol.hasInstance](x) { junk(3); return see(x).length > 3; } }
const conv = () => ({ v: fresh(), valueOf() { junk(3); return see(this.v); } }), prim = () => ({ v: fresh(), [Symbol.toPrimitive](h) { junk(3); return h + see(this.v); } }), key = () => ({ v: fresh(), toString() { junk(3); return "k" + see(this.v); } });
const px = () => new Proxy({ v: fresh() }, { get(t, k, r) { junk(3); return k === "v" ? t.v : see(t.v) + String(k); }, set(t, k, v) { junk(3); t.v = v; return true; }, has(t, k) { junk(3); return see(t.v).length > 2; }, apply() { return 1; } }), pf = () => new Proxy(function (a) { return see(a); }, { apply(t, th, l) { junk(3); return see(l[0]) + see(th) + l.length; } });
for (let i = 0; i < 40; i++) {
  note("c", [c1(f1, fresh()), c2(makes(), fresh(), fresh()), c1(bnd(), fresh()), c2(bnd(), fresh(), fresh()), c3(f3, fresh(), fresh(), fresh(), fresh()), c1(pf(), fresh())].join(" "));
  note("a", [ap(f3, fresh(), [fresh(), fresh(), fresh()]), rap(f3, fresh(), [fresh(), fresh(), fresh()]), ap(bnd(), null, [fresh(), fresh()]), sp(fr, [fresh(), fresh(), fresh()]), sp(bnd(), new Set([fresh(), fresh()])), ap(fr, null, { length: 2, 0: fresh(), get 1() { junk(3); return fresh(); } }), rap(pf(), fresh(), [fresh()])].join(" "));
  const o = nw(C, fresh()); note("m", [mm(o, fresh(), fresh()), m1(o, "run", fresh()), g(o), (s(o, fresh()), g(o)), g(nw(C, fresh())), m1({ run: bnd() }, "run", fresh()), is(fresh(), C), is(o, C)].join(" "));
  note("o", [add(conv(), conv()), add("t" + i, prim()), add(prim(), i), cmp(conv(), conv()), cat(prim(), key(), conv()), cat("long text " + i, prim(), "another " + i), add(key(), "tail of it")].join(" "));
  const d = {}; se(d, key(), fresh()); se(d, "n" + i, fresh()); se(d, prim(), "v" + i); note("k", [Object.keys(d).join(), see(ge(d, Object.keys(d)[0])), see(ge(d, "n" + i)), own(d, key()), ge(px(), "q" + i), see(px().v), own(px(), "z" + i), (() => { const p = px(); se(p, "x", fresh()); return see(p.v); })()].join(" "));
  note("b", [[3, 1, 2].map((x) => fresh()).map(see).join(), c1(Array.from, { length: 2, get 0() { junk(2); return see(fresh()); } }).length, [fresh(), fresh()].sort((a, b) => { junk(2); return b.mark - a.mark; }).map(see).join(), "a-b".replace("-", () => { junk(3); return see(fresh()); }), ("x" + i + "y" + i).split(String(i)).join(), JSON.stringify({ toJSON() { junk(2); return fresh(); } })].join(" "));
}
const lazy = {}; Object.defineProperty(lazy, "far", { get: function () { junk(2); return fresh(); }.bind(null), configurable: true }); const chainOf = (o) => see(o.far) + see(o.far); for (let i = 0; i < 20; i++) note("l", chainOf(lazy));
flush(); console.log(total, sum);
