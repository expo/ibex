// Node 24.24.0
// Random tables, formats, groups and clones, of the values of random2.js.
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

const tame = (v) => { try { return typeof v === "symbol" ? 1 : v; } catch { return 1; } };
const table = (d) => { const n = r(6), cols = Array.from({ length: 1 + r(5) }, () => pick(keys)); const row = () => { switch (r(9)) { case 0: return prim(); case 1: return list(1).slice(0, r(6)); case 2: return make(1); default: { const o = {}; for (const k of cols) if (r(5)) o[k] = r(4) ? prim() : make(d); return o; } } }; switch (r(9)) { case 0: return new Map(Array.from({ length: n }, () => [prim(), r(2) ? prim() : row()])); case 1: return new Set(Array.from({ length: n }, row)); case 2: { const o = {}; for (let i = 0; i < n; i++) o[pick(keys)] = row(); return o; } case 3: return new Map(Array.from({ length: n }, () => [prim(), row()])).entries(); case 4: return make(2); case 5: return new Set(Array.from({ length: n }, prim)).values(); default: return Array.from({ length: n }, row); } };
const marks = ["%s", "%d", "%i", "%f", "%j", "%o", "%O", "%c", "%%", "%", "%x", " text ", "é", "\n", "%s%s", "%5d", "😀"];
const T = (f) => { try { f(); } catch (e) { console.log("threw", e.name); } };
for (let i = 0; i < 3000; i++) try {
  erred = false;
  switch (r(6)) {
    case 0: case 1: { const v = table(1 + r(2)); if (erred) break; /* `stack`, once assigned, is a column too */ T(() => r(4) ? console.table(v) : console.table(v, Array.from({ length: r(4) }, () => pick(keys)))); break; }
    case 2: case 3: { let f = ""; for (let n = r(5); n > 0; n--) f += pick(marks); const l = Array.from({ length: r(4) }, () => make(r(3))); if (erred) f = f.replaceAll("%o", "%O"); if (l.some((x) => typeof x === "function" || typeof x === "object")) f = f.replaceAll("%j", "%O"); if (l.some((x) => typeof x === "function" || Array.isArray(x))) f = f.replaceAll("%s", "%O"); T(() => console.log(f, ...l)); break; }
    case 4: { if (r(2)) T(() => console.group(pick(texts), prim())); else console.groupEnd(); break; }
    case 5: { const v = make(3); let c; T(() => { try { c = structuredClone(v); } catch (e) { c = e.name === "DataCloneError" ? "cannot" : e.name; } }); if (!erred) T(() => console.log(c)); break; }
  }
} catch (e) { console.log("made", e.name); }
