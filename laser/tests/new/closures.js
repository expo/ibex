// Variables: when they are not set yet, loops that make closures, functions in blocks, constants, labels.
try { console.log(early); let early = 1 } catch (e) { console.log(e.name + ": " + e.message) }
function use() { return later } try { use() } catch (e) { console.log(e.message) } const later = "now"; console.log(use());
try { const c = 1; c = 2 } catch (e) { console.log(e.name + ": " + e.message) } try { (() => { const k = 1; const f = () => { k++ }; f() })() } catch (e) { console.log(e.message) }
function tdz(n) { if (n) { try { return x } catch (e) { return e.message } } let x = 5; return x } console.log(tdz(0), tdz(1));
function sw(n) { switch (n) { case 0: let v = "zero"; return v; case 1: try { return v } catch (e) { return e.message } } } console.log(sw(0), sw(1));
const fs = []; for (let i = 0; i < 3; i++) fs.push(() => i); console.log(fs.map(f => f())); var gs = []; for (var j = 0; j < 3; j++) gs.push(() => j); console.log(gs.map(f => f())); const ks = []; for (const k of [1, 2]) ks.push(() => k); for (const k in { a: 1, b: 2 }) ks.push(() => k); console.log(ks.map(f => f()));
const inc = []; for (let i = 0; i < 3; i++) { inc.push(() => i++); i += 0 } console.log(inc[0](), inc[0](), inc[1]());
{ function inBlock() { return "block" } console.log(inBlock()) } console.log(typeof hoisted, hoisted()); function hoisted() { return "h" }
const fact = function self(n) { return n < 2 ? 1 : n * self(n - 1) }; console.log(fact(5), fact.name); const self2 = function me() { const g = () => me; return g() === me }; console.log(self2());
const counter = (() => { let n = 0; return { up: () => ++n, get n() { return n } } })(); counter.up(); counter.up(); console.log(counter.n);
function defaults(a, b = a + 1, c = () => a + b, { d = 4, ...e } = {}, [f = 6] = []) { a = 10; return [a, b, c(), d, e, f] } console.log(defaults(1), defaults(1, 2, undefined, { d: 0, x: 1 }, [undefined])); console.log(defaults.length, ((...r) => r)(1, 2), ((a, ...[b, c]) => [a, b, c])(1, 2, 3));
let [x, y = 2, ...z] = [1, undefined, 3, 4]; [x, y] = [y, x]; console.log(x, y, z); const o = {}; [o.a, o["b"]] = [1, 2]; ({ x: o.c, ...o.rest } = { x: 3, y: 4 }); console.log(o); let q; ({ q = 5 } = {}); console.log(q);
a: for (let i = 0; i < 3; i++) { b: for (let j = 0; j < 3; j++) { if (j == 1) continue a; if (i == 2) break a; console.log(i, j) } } done: { if (x) break done; console.log("no") } sw2: switch (1) { case 1: for (;;) break sw2 }
function outer() { const r = []; function a() { r.push("a"); if (r.length < 4) b() } function b() { r.push("b"); a() } a(); return r } console.log(outer());
var hoist = typeof hv; var hv = 1; console.log(hoist, hv); function dup(a, b) { var a; return a } console.log(dup(5)); const seq = (1, 2, 3); console.log(seq, void 0, !!"" + "x", +[] + +"3");
const chain = { a: { b: null, f() { return this.v }, v: 7 } }; console.log(chain?.a?.b?.c.d, chain.a?.f(), chain.a.g?.(), chain["a"]?.["v"], (chain.a?.f)(), delete chain?.a?.v, chain.a.v); console.log(null ?? "d", 0 ?? "d", 0 || "d", "" && "d", null?.x, undefined?.[1]);
var that = this; console.log(that, (function () { return this })(), (() => this)()); console.log([1, 2, 3].map(function (x) { return x * this.k }, { k: 2 })); const ob = { v: 1, m() { return [1].map(() => this.v) } }; console.log(ob.m()); do { var once = 1 } while (false); console.log(once); if (0) var never = 1; console.log(never);
class K { static #n = 0; id = ++K.#n; static total() { return K.#n } } new K(); new K(); console.log(K.total(), new K().id); const { length } = "four"; console.log(length); for (let i = 0, n = 2; i < n; i++) setTimeout(() => console.log("t", i)); let und; und?.x; console.log(typeof und);
