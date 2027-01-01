// o[k] = x and o[k] on records, moved objects, lists and dictionaries, with texts put together, names, symbols, numbers as texts and objects, while forms and prototypes change
"use strict";
let ran = 0; const hat = { v: 0 }; function any(x) { hat.v = x; return hat.v; }
function say(x) { return typeof x === "string" ? "'" + x + "'" : typeof x === "symbol" ? "sym" : Object.is(x, -0) ? "-0" : x !== null && typeof x === "object" ? "ob" : typeof x === "function" ? "fn" : String(x); }
function tried(f, a, b, c) { const n = ran; let r; try { r = say(f(a, b, c)); } catch (e) { r = e instanceof Error ? e.name : "thrown"; } return r + (ran === n ? "" : "*" + (ran - n)); }
let sum = 0, held = []; function line(...a) { const s = a.join(" "); for (let i = 0; i < s.length; i++) sum = (Math.imul(sum, 31) + s.charCodeAt(i)) | 0; held.push(s); if (held.length === 5) { console.log(sum, held.join(" | ")); held = []; } }
const s1 = Symbol("one"), s2 = Symbol.iterator, s3 = Symbol("never");
class Rec { constructor(i) { this.a = i; this.b = "b"; this.n = 1.5; this.same = 7; } get got() { ran++; return this.a; } set got(x) { ran++; this.a = x; } }
class Sub extends Rec { constructor(i) { super(i); this.c = null; } }
class Maybe { constructor(i) { this.a = i; if (i & 1) this.extra = i; if (i & 2) this.b = "m"; if (i & 4) this.n = undefined; } }
const make = [(i) => new Rec(i), (i) => new Sub(i), (i) => ({ a: i, b: "b", n: 1.5, same: 7 }), (i) => { const o = { a: i, b: "x" }; delete o.b; return o; }, (i) => { const o = new Rec(i); Object.defineProperty(o, "extra", { value: 1, writable: true, enumerable: true, configurable: true }); o["more" + i] = 2; return o; }, (i) => [i, "a", 2.5], (i) => { const l = [i]; l.a = 5; l[s1] = 6; return l; }, (i) => { const d = {}; for (let j = 0; j < 12; j++) d["k" + j] = j; return d; },
	(i) => ({ [s1]: i, a: 1 }), (i) => Object.freeze(new Rec(i)), (i) => Object.freeze([i]), (i) => Object.create(new Rec(i)), (i) => { const o = new Rec(i); Object.defineProperty(o, "a", { value: 9, writable: false }); return o; }, (i) => { const o = new Rec(i); Object.defineProperty(o, "b", { set(x) { ran++; }, get() { ran++; return "g"; } }); return o; }, (i) => new Map([[i, 1]]), (i) => (x) => x, (i) => Rec, (i) => "text", (i) => i, (i) => new Uint8Array(3), (i) => Object.preventExtensions(new Rec(i)), (i) => Object.seal({ a: i }), (i) => new Maybe(i), (i) => new Maybe(i + 1), (i) => Object.freeze(new Maybe(i)), (i) => Symbol.for("sy"), (i) => 12n, (i) => i > 9, (i) => null];
const half = ["a", "sa", "ext", "k1", "go", "leng", "0", "-", "x"], rest = ["", "me", "ra", "1", "t", "th", "0", "1", "y"];
const keys = [...half.map((h, i) => h + rest[i]), "a", "b", "n", "same", "c", "got", "extra", "k11", "length", "constructor", "toString", s1, s2, s3, 0, 1, "1", -1, 1.5, { toString() { ran++; return "a"; } }, [["b"]], null];
const vals = [1, 7, "b", 2.5, null, undefined, { z: 1 }, -0, [1], true, NaN, "long enough to be a text of its own"];
const get = (o, k) => o[k], set = (o, k, x) => { o[k] = x; return o[k]; }, add = (o, k) => { o[k] += 1; return o[k]; }, inc = (o, k) => o[k]++;
const has = (o, k) => k in o, own = (o, k) => Object.prototype.hasOwnProperty.call(o, k), own2 = (o, k) => Object.hasOwn(o, k), shown = (o, k) => Object.prototype.propertyIsEnumerable.call(o, k);
let seed = 7; const pick = (n) => ((seed = (Math.imul(seed, 1103515245) + 12345) >>> 0) >>> 9) % n;
const objs = make.map((f, i) => f(i));
const show = (o) => o === null || typeof o !== "object" ? "-" : Reflect.ownKeys(o).filter((k) => k !== "stack").slice(0, 14).map((k) => { const d = Reflect.getOwnPropertyDescriptor(o, k); return String(k) + ("value" in d ? say(d.value) : "acc") + (d.writable ? "w" : "") + (d.enumerable ? "e" : ""); }).join();
function round(what, n) { for (let r = 0; r < n; r++) { const i = pick(objs.length), k = pick(keys.length), v = pick(vals.length), o = any(objs[i]); if (i === 16 && r % 2) continue;
	line(what, i, k, v, tried(has, o, keys[k]), tried(own, o, keys[k]), tried(own2, o, keys[k]), tried(shown, o, keys[k]), tried(get, o, keys[k]), i === 16 ? "" : tried(set, o, keys[k], vals[v]), tried(get, o, keys[k]), i === 16 ? "" : tried(add, o, keys[k]), i === 16 ? "" : tried(inc, o, keys[k]), tried(own, o, keys[k]), tried(has, o, keys[k])); if (r % 7 === 0) line("now", i, show(o)); if (r % 11 === 0) { const j = pick(make.length); objs[j] = make[j](r); } } }
round("first", 1500);
Object.defineProperty(Rec.prototype, "same2", { get() { ran++; return 1; }, configurable: true }); Rec.prototype.extra = "above"; Rec.prototype[s3] = "sym above"; round("above has more", 700);
Object.defineProperty(Rec.prototype, "extra", { value: "fixed", writable: false, configurable: true }); round("read-only above", 700); delete Rec.prototype.extra; delete Rec.prototype[s3];
Object.defineProperty(Sub.prototype, "k11", { set(x) { ran++; }, configurable: true }); round("a setter above", 700); delete Sub.prototype.k11; round("gone", 500);
// Values that only the object has, written through a key that is put together
for (let i = 0; i < 400; i++) { const o = any(i & 1 ? new Rec(0) : new Sub(0)), k = "abn"[i % 3] + ""; o[k] = { deep: [i] }; const junk = []; for (let j = 0; j < 8; j++) junk.push({ j }); if (i % 20 === 0) line("held", o[k].deep[0], junk.length); }
Array.prototype[s3] = "lists"; Object.prototype.sadly = 1; round("built in", 500); delete Array.prototype[s3]; delete Object.prototype.sadly; round("end", 300); while (held.length) line("end");
