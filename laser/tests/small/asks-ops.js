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
// Each operator with every pair, and instanceof with everything that can stand on its right.
const ops = { add: (a, b) => a + b, sub: (a, b) => a - b, mul: (a, b) => a * b, div: (a, b) => a / b, mod: (a, b) => a % b, exp: (a, b) => a ** b, and: (a, b) => a & b, or: (a, b) => a | b, xor: (a, b) => a ^ b, shl: (a, b) => a << b, shr: (a, b) => a >> b, ushr: (a, b) => a >>> b, lt: (a, b) => a < b, le: (a, b) => a <= b, gt: (a, b) => a > b, ge: (a, b) => a >= b, eq: (a, b) => a == b, ne: (a, b) => a != b, same: (a, b) => a === b, nsame: (a, b) => a !== b, tpl: (a, b) => `${a}-${b}`, join: (a, b) => "<" + a + "|" + b + ">" };
const uns = { neg: (a) => -a, plus: (a) => +a, not: (a) => !a, inv: (a) => ~a, type: (a) => typeof a, inc: (a) => { a++; return a; }, dec: (a) => --a, inc2: (a) => a++, t: (a) => `${a}`, truth: (a) => a ? 1 : 0, nul: (a) => a == null, nn: (a) => a ?? "nothing" };
const conv = [{ valueOf() { ran++; return 5; } }, { toString() { ran++; return "tt"; } }, { [Symbol.toPrimitive](h) { ran++; return h; } }, { [Symbol.toPrimitive]() { return {}; } }, { valueOf() { throw "stop"; } }, { valueOf: 1, toString: 1 }, { [Symbol.toPrimitive]: null, valueOf() { return 3n; } }, { get valueOf() { ran++; return () => 8; } }];
const texts = ["10", " 12 ", "0x1f", "1e3", "-", "Infinity", "-0", "abc", "abd", "ÿ", "Ā", "\u{1F600}", "a longer text of some characters", "a longer text of some characterz", "9", "1n"];
const skip = new Set(["err", "date", "prom", "weak"]); const pool = all.filter((x) => !skip.has(names.get(x))).concat(conv, texts);
for (let i = 0; i < conv.length; i++) names.set(conv[i], "c" + i);
for (let round = 0; round < 500; round++) for (const n in ops) { let a = chance(pool.length), b = chance(4) ? chance(pool.length) : a; if (!/^(eq|ne|same|nsame)$/.test(n)) { while (typeof pool[a] === "function") a = chance(pool.length); while (typeof pool[b] === "function") b = chance(pool.length); } note(n + " " + a + "," + b, tried(ops[n], pool[a], pool[b])); }
for (let a = 0; a < pool.length; a++) for (const n in uns) if (typeof pool[a] !== "function" || /^(not|type|truth|nul|nn)$/.test(n)) note(n + a, tried(uns[n], pool[a]));
function Old() { } function Other() { } Old.prototype.v = 1; const right = [A, B, Old, Other, Object, Array, Function, Error, E2, Map, Uint8Array, bound, arrow, fproxy, plain, {}, 5, null, undefined, "x", Math.max, Proxy, Symbol, { [Symbol.hasInstance](v) { ran++; return v; } }, { [Symbol.hasInstance]: 5 }, class { static [Symbol.hasInstance](v) { ran++; return v === 1; } }, class extends A { }, Old.bind(null), new Proxy(A, { get(t, k) { ran++; return Reflect.get(t, k); } }), (() => { const f = function () { }; f.prototype = 5; return f; })()];
const is = (a, b) => a instanceof b; const isA = (a) => a instanceof A, isOld = (a) => a instanceof Old, isErr = (a) => a instanceof Error, isObj = (a) => a instanceof Object;
all.push(new Old(), new Other(), Object.create(new Old()), Object.create(A.prototype), new Proxy(new A(), {}), new Proxy(new A(), { getPrototypeOf() { ran++; return Old.prototype; } }), Object.setPrototypeOf(() => 1, Old.prototype), Object.setPrototypeOf([1], B.prototype));
const turn = [() => { Old.prototype = { v: 2 }; all.push(new Old()); }, () => { Other.prototype = Old.prototype; }, () => { Object.setPrototypeOf(Old.prototype, chance(2) ? A.prototype : Object.prototype); }, () => { Object.defineProperty(Old, Symbol.hasInstance, { value: chance(2) ? undefined : (v) => { ran++; return true; }, configurable: true }); }, () => { delete Old[Symbol.hasInstance]; }, () => { Object.setPrototypeOf(Old, chance(2) ? Function.prototype : { __proto__: Function.prototype, [Symbol.hasInstance]() { ran++; return true; } }); }, () => { Object.setPrototypeOf(B, chance(2) ? A : Function.prototype); }, () => { all[22] = Object.setPrototypeOf(new A(), chance(2) ? B.prototype : Old.prototype); }, () => { all[22] = new A(); }];
for (let round = 0; round < 400; round++) { if (round % 5 === 4) turn[chance(turn.length)]();
  for (let j = 0; j < 14; j++) { const a = chance(all.length), b = chance(right.length); note(a + " is " + b, tried(is, all[a], right[b])); }
  for (const f of [isA, isOld, isErr, isObj]) { const a = chance(3) ? chance(all.length) : all.length - 1 - chance(8); note("one " + a, tried(f, all[a])); } }
flush(); console.log(total, sum);
