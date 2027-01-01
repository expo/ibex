// Values that change each other while they are shown: by custom inspect functions, getters, tags, proxies and names.
let s = 777; const r = (n) => (s = (Math.imul(s, 1103515245) + 12345) >>> 0) / 65536 % n | 0;
const pick = (l) => l[r(l.length)];
class Point { constructor(x, y) { this.x = x; this.y = y; } }
class Far extends Point { constructor() { super(1, 2); this.z = [3]; } get w() { return 1; } }
class Tagged { get [Symbol.toStringTag]() { return "Tag"; } constructor() { this.t = 1; } }
class MyMap extends Map {} class MySet extends Set {} class MyList extends Array {} class MyErr extends Error {} class Named extends Error { constructor(m) { super(m); this.name = "Other"; this.code = 5; } }
class MyDate extends Date {} class MyRe extends RegExp {} class MyBytes extends Uint8Array {} class MyFn { static a = 1; static m() {} }
const texts = ["", "a", "it's", 'say "hi"', "`tick`", "it's \"both\"", "it's \"all\" `three`", "${x}", "'${", "line\nbreak", "tab\tcr\r\b\f\v", "\x00\x01\x7f\x80\x9f\xa0", "naïve", "日本語テキスト", "😀🎉", "\ud800", "\udc00x", "a\\b", "x".repeat(17), "word ".repeat(18), "multi\nline text that is\nlonger than sixteen", "ー", "e\u0301\u200b", "ﬀ한글", "~!@#", "constructor", "__proto__"];
const keys = ["a", "b", "key", "with-dash", "with space", "1x", "_u", "$d", "é", "日", "", "length", "name", "it's", "a\nb", "0", "17", "4294967295", "constructor2", "UPPER", "x".repeat(30)];
const syms = [Symbol(), Symbol("s"), Symbol("two words"), Symbol.for("reg"), Symbol.match, Symbol("")];
const nums = () => pick([0, -0, 1, -1, 1.5, NaN, Infinity, -Infinity, 1e21, 1e-7, 123456789, 0.1 + 0.2, 5e-324, 2 ** 53, r(100), r(1e6), -r(1000), r(1e6) / 1000]);
const prim = () => { switch (r(9)) { case 0: return undefined; case 1: return null; case 2: return r(2) === 0; case 3: return BigInt(r(1000)) * 10n ** BigInt(r(30)) * (r(2) ? 1n : -1n); case 4: return pick(syms); case 5: case 6: return pick(texts); default: return nums(); } };
const named = (o, d) => { for (let i = r(4); i > 0; i--) { const k = pick(keys); try { if (r(6)) { const v = make(d - 1); if (k === "name" && typeof v === "function" || k === "length" && v > 1e6) continue; /* its source text, and a mistake of the engine */ o[k] = v; } else if (r(2)) Object.defineProperty(o, k, { get() { return 1; }, enumerable: r(3) > 0, configurable: true }); else Object.defineProperty(o, k, { get() { return 1; }, set(x) {}, enumerable: true, configurable: true }); } catch {} } if (!r(6)) try { o[pick(syms)] = make(d - 1); } catch {} return o; };
const list = (d) => { const l = []; const n = pick([0, 1, 2, 3, 5, 6, 7, 8, 12, 26, 27, 99, 100, 101, 102, 130]); const kind = r(7); for (let i = 0; i < n; i++) { if (kind === 0) l.push(r(10 ** r(7))); else if (kind === 1) l.push(pick(texts)); else if (kind === 2) l.push("i" + r(10 ** r(5))); else if (kind === 3) { if (r(3)) l[i] = r(100); else l.length = i + 1; } else if (kind === 4) l.push(prim()); else if (kind === 5) l.push(n < 14 ? make(d - 1) : BigInt(r(1000))); else l.push(-r(100) / 4); } return l; };
let erred = false; // `%o` shows how V8 keeps the stack of an error
function make(d) {
  if (d <= 0) return prim();
  switch (r(30)) {
    case 0: case 1: case 2: { const o = {}; const n = r(7); for (let i = 0; i < n; i++) o[pick(keys)] = make(d - 1); return o; }
    case 3: case 4: case 5: return list(d);
    case 6: return named(list(d), d);
    case 7: { const m = r(4) ? new Map() : new MyMap(); for (let i = r(6); i > 0; i--) m.set(make(d - 1), make(d - 1)); return r(5) ? m : named(m, d); }
    case 8: { const m = r(4) ? new Set() : new MySet(); for (let i = r(6); i > 0; i--) m.add(make(d - 1)); return r(5) ? m : named(m, d); }
    case 9: { const m = new Map([[make(d - 1), 1], ["k", make(d - 1)], [3, [1, 2]]]); const it = pick([() => m.keys(), () => m.values(), () => m.entries(), () => new Set(m.keys()).values(), () => new Set(m.keys()).entries()])(); if (r(2)) it.next(); return it; }
    case 10: { const T = pick([Uint8Array, Int8Array, Uint16Array, Int32Array, Float32Array, Float64Array, Uint8ClampedArray, BigInt64Array, BigUint64Array, MyBytes]); const t = new T(pick([0, 1, 3, 6, 7, 20, 99, 100, 101, 150])); for (let i = 0; i < t.length; i++) t[i] = typeof t[0] === "bigint" ? BigInt(r(1000)) : r(10 ** r(6)) / 4; if (r(4)) return t; named(t, d); delete t.length; /* Node asks for it, and says "1 more item" of an empty one */ return t; }
    case 11: { erred = true; const e = new (pick([Error, TypeError, RangeError, MyErr, Named]))(pick(texts)); e.stack = r(2) ? undefined : pick(["", "Error: one\n    at f (x.js:1)", "TypeError: other", String(e)]); if (r(3) === 0) e.cause = make(d - 1); if (r(3) === 0) named(e, d); return e; }
    case 12: return new Point(make(d - 1), make(d - 1));
    case 13: return pick([() => new Far(), () => new Tagged(), () => new MyList(1, 2, 3), () => new MyFn()])();
    case 14: return named(Object.create(pick([null, null, Object.create(null), { up: 1 }, Point.prototype, new Point(1, 2), [], new Map()])), d);
    case 15: { const o = { d }; o.self = o; o.list = [o, { o }]; return r(2) ? o : o.list; }
    case 16: return pick([function f() {}, () => 1, class {}, class A {}, class B extends Point {}, async function g() {}, function* h() {}, async function* k() {}, Math.max, MyFn, async () => 1, class extends null {}, (() => () => {})()]);
    case 17: { const f = pick([() => function f() {}, () => class Q { static x = 1; }])(); return named(f, d); }
    case 18: { const v = r(5) ? new Date(r(1e6) * 1e6) : new Date(NaN); return r(3) ? v : named(r(2) ? v : new MyDate(5), d); }
    case 19: return r(3) ? pick([/a/g, /[/]\n/iu, new RegExp("x\ny"), new MyRe("z", "m")]) : named(/q/, d);
    case 20: return pick([() => new Number(prim0()), () => new String(pick(texts)), () => new Boolean(true), () => Object(5n), () => Object(pick(syms)), () => named(new String("abc"), d), () => named(new Number(-0), d)])();
    case 21: { const b = new ArrayBuffer(pick([0, 1, 8, 49, 50, 51, 100, 101, 102, 200])); new Uint8Array(b).fill(r(256)); return r(2) ? b : new DataView(b, r(2) && b.byteLength ? 1 : 0); }
    case 22: return pick([() => new WeakMap(), () => new WeakSet(), () => Promise.resolve(make(d - 1)), () => new Promise(() => {}), () => named(Promise.resolve(1), d)])();
    case 23: return (function () { return arguments; })(...list(1).slice(0, 9));
    case 24: { const o = make(d - 1) ?? {}; return o[0] === null ? o : new Proxy(o, {}); } // Node calls a proxy of [null] revoked, by mistake
    case 25: { const o = make(d - 1); const q = o && Object.getPrototypeOf(o); return q === Object.prototype || q === Array.prototype ? Object.freeze(o) : o; }
    case 26: { const o = { [Symbol.toStringTag]: pick(["Tag", "Object", "", 5]), a: 1 }; return o; }
    case 27: { const o = named({}, d); Object.defineProperty(o, Symbol.toStringTag, { value: "Hidden", enumerable: false }); return o; }
    default: return named({}, d);
  }
}
const prim0 = () => pick([1, -0, NaN, 2.5]);
const opt = () => { const o = {}; const has = (n) => r(n) === 0; if (has(3)) o.depth = pick([0, 1, 3, 5, null, Infinity]);  if (has(4)) o.compact = pick([false, 0, 1, 2, 4, 9]); if (has(4)) o.breakLength = pick([20, 60, 79, 81, 120, Infinity]); if (has(5)) o.sorted = true; if (has(5)) o.getters = pick([true, "get", "set"]); if (has(5)) o.maxArrayLength = pick([0, 1, 3, 7, null]); if (has(5)) o.maxStringLength = pick([0, 1, 5, 20, null]); if (has(6)) o.showProxy = true; if (has(9)) o.customInspect = false; if (o.showHidden) delete o.getters; /* what a built-in getter throws has a stack */ return o; };
const custom = Symbol.for("nodejs.util.inspect.custom"); let all = [], junk = [];
const change = () => { const o = pick(all); if (!o) return; junk = []; for (let i = 0; i < 40; i++) junk.push({ i, l: [i, "t" + i] }); try { switch (r(9)) { case 0: o[pick(keys)] = [junk[r(40)]]; break; case 1: delete o[pick(keys)]; break; case 2: if (Array.isArray(o)) o.length = r(o.length + 1); break; case 3: if (Array.isArray(o)) o.push({ late: [r(9)] }); break; case 4: if (o.set) o.set(r(9), { late: 1 }); else if (o.add) o.add([r(99)]); break; case 5: if (o.clear) o.clear(); break; case 6: if (o.delete) for (const k of o.keys()) { o.delete(k); break; } break; case 7: if (Array.isArray(o)) o.shift(); break; case 8: for (const k of Object.keys(o)) if (r(2)) o[k] = "text " + r(1e6); break; } } catch {} };
const live = (d) => { const text = "live " + r(1e6); switch (r(5)) {
  case 0: return { [custom]() { change(); return text; }, a: 1 };
  case 1: return { [custom](d, o, inspect) { change(); return { again: [text], l: r(2) ? all[0] && [1] : inspect([text, { d }], o) }; } };
  case 2: { const o = { get [Symbol.toStringTag]() { change(); return text; }, x: [d] }; return o; }
  case 3: { const o = { x: 1, get g() { change(); return [text, { text }]; }, z: { d } }; return o; }
  default: { class C { constructor() { this.v = [d]; } get [Symbol.toStringTag]() { change(); return "T" + r(100); } } return new C(); } } };
const grow = (d) => { if (d <= 0 || r(5) === 0) return r(3) ? live(d) : prim(); let v; const n = 1 + r(5); switch (r(4)) { case 0: v = []; for (let i = 0; i < n; i++) v.push(grow(d - 1)); break; case 1: v = {}; for (let i = 0; i < n; i++) v[pick(keys)] = grow(d - 1); break; case 2: v = new Map(); for (let i = 0; i < n; i++) v.set(r(3) ? r(20) : grow(d - 1), grow(d - 1)); break; default: v = new Set(); for (let i = 0; i < n; i++) v.add(grow(d - 1)); } all.push(v); return v; };
for (let i = 0; i < 2500; i++) { all = []; erred = false; const v = grow(1 + r(3)); const o = opt(); if (r(3) === 0) o.getters = true; try { if (r(12) === 0) console.table(v); else console.dir(v, o); } catch (e) { console.log("threw", e.name); } }
