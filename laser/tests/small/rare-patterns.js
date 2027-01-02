// Patterns of every kind, over everything that can be gone over, with things that log, throw or end early.
"use strict";
const out = []; const log = (...a) => { out.push(a.map(String).join(" ")); };
const attempt = (name, f) => { let r; try { r = f(); } catch (e) { r = told(e); } log(name, "=>", typeof r === "object" && r !== null ? JSON.stringify(r, (k, v) => typeof v === "bigint" ? v + "n" : v) : String(r)); };
const told = (e) => { if (!(e instanceof Error)) return "threw " + String(e); const m = /^(Cannot (read|set) properties of .* \((reading|setting) '[^#]*|Cannot access '.*|Cannot delete property '[^']*'|Assignment to constant.*|\w+ is not defined)/.exec(e.message); return e.constructor.name + (e.constructor === Error ? ": " + e.message : m ? ": " + m[0] : ""); };
const churn = (n = 200) => { let a = []; for (let i = 0; i < n; i++) a.push({ i, s: "x" + i }); return a.length; };
const noisy = (name, items, opts = {}) => ({ [Symbol.iterator]() { let i = 0; log(name, "open"); return { next() { churn(20); log(name, "next", i); if (opts.throwAt === i) throw new Error("next " + i); return i < items.length ? { value: items[i++], done: false } : { value: "end", done: true }; }, return(v) { log(name, "return"); if (opts.badReturn) return 5; if (opts.throwReturn) throw new Error("return"); return {}; } }; } });
const d = (name, v) => { log("default", name); churn(20); return v; };

const over = {
  list: () => [1, 2, 3, 4], short: () => [1], empty: () => [], holes: () => [, 2, , 4], undef: () => [undefined, null, 0, ""],
  text: () => "a😀bc\ud83d", set: () => new Set([5, 6, 7]), map: () => new Map([[1, "a"], [2, "b"]]), typed: () => new Uint8Array([9, 8, 7]), floats: () => new Float64Array([1.5, NaN, -0]),
  gen: () => (function* () { try { yield 1; yield 2; yield 3; yield 4; } finally { log("gen finally"); } })(), args: () => (function () { return arguments; })(1, 2, 3), big: () => new BigInt64Array([5n, -6n]),
  entries: () => [7, 8].entries(), noisy: () => noisy("it", [1, 2, 3]), number: () => 5, nul: () => null, und: () => undefined, obj: () => ({}), half: () => ({ [Symbol.iterator]() { return 5; } }), halfNext: () => ({ [Symbol.iterator]() { return { next() { return 5; } }; } }),
};
for (const k of Object.keys(over)) {
  attempt(k + " two", () => { const [a, b] = over[k](); return [a, b]; });
  attempt(k + " def", () => { const [a = d("a", 10), b = d("b", 20), c = d("c", 30), e = d("e", 40), f = d("f", 50)] = over[k](); return [a, b, c, e, f].map(String); });
  attempt(k + " hole", () => { const [, a, , b] = over[k](); return [a, b].map(String); });
  attempt(k + " rest", () => { const [a, ...r] = over[k](); return [String(a), r.length, r.map(String), Array.isArray(r), 0 in r, 1 in r]; });
  attempt(k + " all", () => { const [...r] = over[k](); return [r.length, r.map(String)]; });
  attempt(k + " restpat", () => { const [a, ...[b, ...{ length }]] = over[k](); return [String(a), String(b), length]; });
  attempt(k + " none", () => { const [] = over[k](); return "ok"; });
  attempt(k + " param", () => (([a, b = 2, ...c], { x = d("x", 1), ...y } = { z: 1, q: 2 }) => [String(a), String(b), c.length, x, y])(over[k]()));
  if (k !== "typed" && k !== "floats" && k !== "big") attempt(k + " obj", () => { const { length, 0: z, [d("key", "size")]: s = "none", ...r } = over[k](); return [length === undefined ? "u" : length, String(z), typeof s, Object.keys(r)]; });
  attempt(k + " loop", () => { let n = 0; for (const [a, b] of [over[k](), over[k]()]) n += (a === undefined) + (b === undefined) * 10; return n; });
}
// throwing in the middle closes, but not if the iterator itself threw or was done
attempt("throw in default", () => { const [a, b = (() => { throw new Error("def"); })()] = noisy("t", [1, undefined, 3]); return a; });
attempt("throw in next", () => { const [a, b] = noisy("n", [1, 2, 3], { throwAt: 1 }); return a; });
attempt("throw in return", () => { const [a] = noisy("r", [1, 2, 3], { throwReturn: true }); return a; });
attempt("bad return", () => { const [a] = noisy("b", [1, 2, 3], { badReturn: true }); return a; });
attempt("both throw", () => { const [a = (() => { throw new Error("first"); })()] = noisy("rr", [undefined], { throwReturn: true }); return a; });
attempt("throw in rest", () => { const [a, ...b] = noisy("s", [1, 2, 3], { throwAt: 2 }); return a; });
attempt("throw in setter", () => { const o = { set x(v) { log("set", v); throw new Error("setter"); } }; [o.x, o.y] = noisy("q", [1, 2, 3]); });
// targets are looked at before the value is taken
attempt("order", () => { const o = {}; const t = (n) => (log("target", n), o); const k = (n) => (log("key", n), n); [t("a")[k("a")] = d("a", 1), t("b")[k("b")], ...t("c")[k("c")]] = noisy("o", [undefined, 2, 3, 4]); return o; });
attempt("order obj", () => { const o = {}; const t = (n) => (log("target", n), o); const s = { get a() { log("get a"); return undefined; }, get b() { log("get b"); return 2; } }; ({ [(log("k1"), "a")]: t("a").x = d("a", 1), b: t("b").y, ...t("c").z } = s); return o; });
attempt("key objects", () => { const key = { toString() { log("toString"); churn(); return "p"; } }; const { [key]: a, ...r } = { p: 1, q: 2 }; return [a, r]; });
attempt("key symbol", () => { const s = Symbol("s"); const { [s]: a, ...r } = { [s]: 1, q: 2, [Symbol.iterator]: 3 }; return [a, Object.getOwnPropertySymbols(r).length, r]; });
attempt("key number", () => { const { 1: a, [2]: b, ["3"]: c, ...r } = { 1: "a", 2: "b", 3: "c", 4: "d", "01": "e" }; return [a, b, c, r]; });
attempt("nested", () => { const { a: { b: [c, { d: e = 5 } = {}] = [1] } = {} } = { a: { b: [7, undefined] } }; return [c, e]; });
attempt("swap", () => { let a = 1, b = 2, c = 3; [a, b, c] = [c, a, b]; return [a, b, c]; });
attempt("swap index", () => { const l = [1, 2, 3]; let i = 0; [i, l[i]] = [2, 9]; return [i, l]; });
attempt("mutate while", () => { const l = [1, 2, 3]; const [a, b = (l.push(4), 0), c] = l; const [e = (l.length = 1, 5), f = 6] = [undefined, l.length]; return [a, b, c, e, f, l]; });
attempt("grow in default", () => { const l = [undefined]; const [a = (l.push(8, 9), 1), b, c] = l; return [a, b, c]; });
attempt("rest is new", () => { const l = [1, 2, 3]; const [...r] = l; r.push(4); return [l, r]; });
attempt("names", () => { const { f = () => 1, g = class { }, h = function () { } } = {}; const [i = () => 2] = []; return [f.name, g.name, h.name, i.name]; });
attempt("null in obj", () => { try { const { a } = null; } catch (e) { return e.constructor.name; } });
attempt("undefined in obj", () => { const { a: { b } } = {}; });
attempt("rest of null", () => { const { ...r } = null; });
attempt("null iter", () => { const [a] = null; });
attempt("rest of text", () => { const { 0: a, ...r } = "héy"; return [a, r]; });
attempt("rest of number", () => { const { ...r } = 5; return r; });
attempt("proxy source", () => { const p = new Proxy({ a: 1, b: 2, c: 3 }, { get(t, k) { churn(); log("get", k); return t[k]; }, ownKeys(t) { log("ownKeys"); return Reflect.ownKeys(t); }, getOwnPropertyDescriptor(t, k) { churn(); log("desc", k); return Reflect.getOwnPropertyDescriptor(t, k); }, has(t, k) { log("has", k); return k in t; } }); const { a, ...r } = p; return [a, r]; });
attempt("getter hides", () => { const s = { get a() { Object.defineProperty(s, "b", { enumerable: false }); delete s.c; s.e = 1; return "A" + churn(); }, b: 2, c: 3, d: 4 }; const { ...r } = s; return r; });
attempt("changed iterator", () => { const own = Array.prototype[Symbol.iterator]; Array.prototype[Symbol.iterator] = function* () { log("own iterator"); yield "x"; yield "y"; }; try { const [a, b, c] = [1, 2, 3]; const [...r] = [4]; const [q, ...s] = [4, 5, 6]; return [a, b, String(c), r.length, q, s.length]; } finally { Array.prototype[Symbol.iterator] = own; } });
attempt("holes with a prototype", () => { Array.prototype[1] = "proto"; try { const [a, b, c] = [1, , 3]; const [...r] = [1, , 3]; const [x, ...y] = [1, , 3]; return [a, b, c, r, y, [...[1, , 3]], Math.max(...[1, , 3]) !== Math.max(...[1, , 3])]; } finally { delete Array.prototype[1]; } });
// in a generator, with a yield in the middle
function* mid() {
  const o = {}; let x;
  [x = yield "a", o.b = yield "b", ...o.c] = [undefined, undefined, yield "c", yield "d"];
  const { [yield "key"]: v = yield "v", ...r } = { k: undefined, m: yield "m" };
  ({ x: o[yield "t"], y: o.z = yield "y" } = { x: churn() });
  return [x, o, v, r];
}
{ const g = mid(); let r = g.next(), i = 0; while (!r.done) { log("mid", r.value); churn(); r = g.next(r.value === "key" ? "k" : r.value + i++); } log(JSON.stringify(r.value)); }
function* stops() { try { const [a, b = yield 1, c] = noisy("g", [1, undefined, 3]); log("not here", a, b, c); } finally { log("fin"); } }
{ const g = stops(); g.next(); log(JSON.stringify(g.return("r"))); const h = stops(); h.next(); try { h.throw(new Error("into")); } catch (e) { log(e.message); } }
// held: what only the pattern has while something runs
attempt("held iterator", () => { const mk = () => { let i = 0; const it = { data: ["p" + churn(), "q", "r"], next() { churn(500); return { get value() { churn(500); return it.data[i++]; }, get done() { churn(500); return i > 2; } }; } }; return { [Symbol.iterator]: () => it }; }; const [a, b, ...c] = mk(); return [a, b, c]; });
attempt("held rest", () => { const [...r] = (function* () { for (let i = 0; i < 40; i++) { churn(100); yield { i, t: "t" + i }; } })(); return r.map((x) => x.i + x.t).join(); });
attempt("held source", () => { const { a, ...r } = { a: 1, get b() { churn(2000); return { t: "b" + churn() }; }, get c() { churn(2000); return ["c" + churn()]; }, d: "d" }; return r; });
console.log(out.join("\n"));
