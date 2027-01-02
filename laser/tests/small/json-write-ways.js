// JSON.stringify in all the ways a program can ask for it, and what can change while it runs.
const t = (f) => { try { return f(); } catch (e) { return e && e.name ? e.name + ": " + e.message : String(e); } };
const say = (...a) => console.log(...a.map((x) => typeof x === "string" ? x : String(x)));
// Objects that are in themselves
{ const a = [1]; a[1] = a; say(t(() => JSON.stringify(a))); }
{ const o = { 5: 1 }; o[5] = o; say(t(() => JSON.stringify(o))); }
class A { constructor() { this.n = 1; } }
{ const p = new A(); p.x = { y: [0, { z: p }] }; say(t(() => JSON.stringify(p))); }
{ const q = Object.create(null); q.a = q; say(t(() => JSON.stringify(q))); }
{ const r = { a: { b: { c: { d: { e: null } } } } }; r.a.b.c.d.e = r; say(t(() => JSON.stringify(r))); }
{ const s = { a: {} }; s.a.toJSON = () => s; say(t(() => JSON.stringify(s))); }
{ const u = { "a b": null, "": 0 }; u["a b"] = u; say(t(() => JSON.stringify(u))); u["a b"] = 0; u[""] = u; say(t(() => JSON.stringify(u))); }
{ const v = { a: { b: { c: null } } }; v.a.b.c = v.a; say(t(() => JSON.stringify(v))); }
{ const w = { "é€": null }; w["é€"] = w; say(t(() => JSON.stringify(w))); }
{ const big = {}; let c = big; for (let i = 0; i < 20; i++) { c["k" + i] = [{}]; c = c["k" + i][0]; } c.back = big.k0; say(t(() => JSON.stringify(big))); }
{ const l = "x".repeat(700), o = {}; o[l] = o; say(t(() => JSON.stringify(o))); }
// The same object twice is no circle
{ const s = { a: 1 }; say(JSON.stringify([s, s, { s, t: s }])); }
// What isn't written
say(JSON.stringify([new Number(3), new String("x"), new Boolean(false), Object(Symbol()), function () {}, Symbol(), undefined, NaN, -0, Infinity, null]));
{ const F = function () {}; F.a = 1; say(JSON.stringify(F), JSON.stringify({ F }), JSON.stringify([F]), JSON.stringify(undefined), JSON.stringify(Symbol()), JSON.stringify(null)); }
say(t(() => JSON.stringify({ a: 1n })), t(() => JSON.stringify(Object(1n))), t(() => JSON.stringify(1n)));
// Proxies
say(JSON.stringify(new Proxy([1, 2], {})), JSON.stringify(new Proxy({ a: 1, b: { c: 2 } }, {})));
say(t(() => { const r = Proxy.revocable([], {}); r.revoke(); return JSON.stringify(r.proxy); }));
{ const log = []; const p = new Proxy({ a: 1, b: [2] }, { get(o, k) { log.push("get " + String(k)); return o[k]; }, ownKeys(o) { log.push("keys"); return Reflect.ownKeys(o); }, getOwnPropertyDescriptor(o, k) { log.push("own " + String(k)); return Reflect.getOwnPropertyDescriptor(o, k); } });
  say(JSON.stringify({ p, q: 1 }), log.join()); }
{ const log = []; const p = new Proxy([1, [2]], { get(o, k) { log.push(String(k)); return o[k]; } }); say(JSON.stringify([p]), log.join()); }
// Texts
say(JSON.stringify("\ud800a\udc00\ud83d\ude00\u2028\x7f\x00\x1f\"\\/\b\t\n\f\r"), JSON.stringify({ "\ud800": 1, "é\n": 2, "": 3, "\"": 4 }));
for (let n = 0; n < 40; n++) for (const c of ["\"", "\n", "\x01", "é", "€", "\ud800", "😀"]) { const s = "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGH".slice(0, n); const x = [s + c, c + s, s + c + s, s + c + c + s + c]; const y = JSON.stringify(x); if (JSON.stringify(JSON.parse(y)) !== y || JSON.parse(y).join() !== x.join()) say("wrong", n, y); if (n % 13 === 0) say(y); }
// Lines
const deep = { a: [], b: {}, c: [1, [2, { d: null }]], e: "f", g: { h: { i: [[[]]] } } };
for (const g of [0, 1, 2, 10, 11, "", " ", "\t", "ab€", "é", "0123456789xyz", new Number(3), new String("--"), 1.9, -1, NaN, null, true, {}, "€", "ab"]) say(JSON.stringify(deep, null, g));
say(JSON.stringify("x", null, 2), JSON.stringify([], null, 2), JSON.stringify({}, null, 2), JSON.stringify([undefined], null, 1), JSON.stringify({ a: undefined }, null, 1));
say(JSON.stringify({ a: 1 }, null, "\ud83d\ude00".repeat(6)).length, JSON.stringify({ "é": ["€", 1.5, true, null, "é", false, 1e300] }, null, 1));
// Lists of names
const all = { 1: "one", b: 2, a: { b: [{ a: 1, c: 2 }], c: 4, 1: "x" }, toString: 5 };
say(JSON.stringify(all, ["a", "b"]), JSON.stringify(all, ["b", "a", "b"]), JSON.stringify(all, [1]), JSON.stringify(all, ["1", 1, new Number(1), new String("a"), {}, null, true, Symbol()]), JSON.stringify(all, []), JSON.stringify(all, ["toString", "valueOf"], 1), JSON.stringify([1, all], ["c"]));
say(JSON.stringify({ get a() { return this.b * 2; }, b: 4 }, ["a", "b"]), JSON.stringify(new A(), ["n", "constructor"]), JSON.stringify(all, new Proxy(["a"], {})));
{ const many = []; for (let i = 0; i < 300; i++) many.push("k" + (i % 150)); const o = {}; for (let i = 149; i >= 0; i -= 7) o["k" + i] = i; say(JSON.stringify(o, many)); }
// A function
say(JSON.stringify(all, function (k, v) { return k === "b" ? [k, this === all] : typeof v === "string" ? v + "!" : v; }));
say(JSON.stringify([1, [2, 3]], function (k, v) { return Array.isArray(this) && typeof k === "string" ? (Array.isArray(v) ? v : k + v) : v; }));
say(JSON.stringify({ a: 1 }, () => undefined), JSON.stringify({ a: 1 }, (k, v) => k ? undefined : v), JSON.stringify([1, 2], (k, v) => k ? undefined : v), JSON.stringify(5, (k, v) => ({ "": v }.x)), JSON.stringify(5, function (k, v) { return k === "" && this[""] === 5 ? { z: v } : v; }));
say(t(() => JSON.stringify({ a: { b: 1 } }, (k, v) => { if (k === "b") throw new RangeError("no b"); return v; })), t(() => JSON.stringify(1, () => 1n)));
// toJSON
{ const log = []; const o = { toJSON(k) { log.push(typeof k + ":" + k); return { k }; } }; say(JSON.stringify([o, o, { x: o }]), JSON.stringify(o), log.join()); }
say(JSON.stringify({ d: new Date(86400000), e: new Date(NaN) }), JSON.stringify(new Date(1e12)), JSON.stringify({ toJSON: 1, a: 2 }), JSON.stringify({ toJSON() {}, a: 2 }), JSON.stringify([{ toJSON() {} }]));
class M { constructor(n) { this.n = n; } toJSON() { return this.n.toFixed(2); } } class N extends M { }
say(JSON.stringify([new M(1), new N(2), { m: new N(3.456) }], (k, v) => typeof v === "string" ? v + "x" : v));
BigInt.prototype.toJSON = function () { return typeof this + this; }; say(JSON.stringify([1n, { a: -2n }])); delete BigInt.prototype.toJSON; say(t(() => JSON.stringify([1n])));
say(JSON.stringify([[], {}])); Object.prototype.toJSON = function () { return Object.keys(this).length; }; say(JSON.stringify([[], {}]), JSON.stringify({ a: 1 })); delete Object.prototype.toJSON; say(JSON.stringify([[], {}]), JSON.stringify({ a: 1 }));
Array.prototype.toJSON = function () { return "list of " + this.length; }; say(JSON.stringify({ a: [1, 2], b: {} }), JSON.stringify(JSON.parse("[1]"))); delete Array.prototype.toJSON; say(JSON.stringify({ a: [1, 2] }));
// Other things
say(JSON.stringify(new Uint8Array([1, 2, 3])), JSON.stringify({ m: new Map([[1, 2]]), s: new Set([1]), r: /x/g, e: new Error("e"), a: (function () { return arguments; })(1, 2) }));
{ const l = [1, 2, , 4]; l.x = 5; say(JSON.stringify(l), JSON.stringify([, 1]), JSON.stringify(new Array(3))); }
{ const o = Object.defineProperty({ a: 1 }, "h", { value: 2, enumerable: false }); say(JSON.stringify(o), JSON.stringify(Object.freeze({ a: 1, b: [2] })), JSON.stringify(Object.create({ up: 1 }, { own: { value: 1, enumerable: true } }))); }
{ const o = { b: 1, 2: 2, a: 3, 1: 4 }; delete o.b; o.b = 5; say(JSON.stringify(o)); o["-1"] = 0; o["01"] = 1; o[4294967294] = 2; o[4294967295] = 3; say(JSON.stringify(o)); }
{ Object.prototype[1] = "from above"; say(JSON.stringify([0, , 2])); delete Object.prototype[1]; Array.prototype[2] = "there"; say(JSON.stringify([0, , , 3])); delete Array.prototype[2]; say(JSON.stringify([0, , , 3])); }
{ const o = {}; for (let i = 0; i < 100; i++) o["n" + (i * 7) % 100] = i; for (let i = 0; i < 100; i += 3) delete o["n" + i]; say(JSON.stringify(o)); }
{ let d = []; for (let i = 0; i < 2000; i++) d = [d]; const s = JSON.stringify(d); say(s.length); d = { a: 1 }; for (let i = 0; i < 1000; i++) d = { d, i }; say(JSON.stringify(d).length); }
say(t(() => { let d = []; for (let i = 0; i < 1e6; i++) d = [d]; return JSON.stringify(d).length; }).slice(0, 40).replace("2000002", "RangeError: Maximum call stack size exce"));
