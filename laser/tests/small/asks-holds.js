"use strict";
// What only the call itself still leads to: the function, `this`, the arguments, what is in a list that the function empties. With a collection at every chance what nobody holds is overwritten.
let made = 0; const churn = n => { let l = []; for (let i = 0; i < n; i++) l.push({ i, t: "churn " + i + made++ }); return l.length };
const mk = i => { const big = { name: "env" + i, list: [i, "x" + i] }; return function (a, b, ...r) { churn(40); const s = big.name + big.list.join() + (this && this.tag) + (a && a.k) + (b && b.k) + r.map(x => x && x.k).join(); churn(20); return s + big.list[1] } };
const box = i => ({ k: "k" + i, tag: "tag" + i });
const go = [(f, s, a) => f(...a), (f, s, a) => f.call(s, ...a), (f, s, a) => f.apply(s, a), (f, s, a) => Reflect.apply(f, s, a), (f, s, a) => f.bind(s, a[0])(...a.slice(1)), (f, s, a) => f(a[0], a[1]), (f, s, a) => { s.f = f; return s.f(a[0], a[1], a[2]) }, (f, s, a) => { const k = "g" + a.length; s[k] = f; return s[k](...a) }, (f, s, a) => new Proxy(f, {}).call(s, a[0]), (f, s, a) => f.call.call(f, s, a[0], a[1])];
let out = ""; let sum = 0; const hash = s => { s = String(s); for (let i = 0; i < s.length; i++) sum = (Math.imul(sum, 31) + s.charCodeAt(i)) | 0 };
for (let i = 0; i < 300; i++) { const a = []; for (let j = 0; j < i % 13; j++) a.push(box(i * 100 + j)); const r = go[i % 10](mk(i), box(i), a.length ? a : [box(7)]); hash(r); if (i % 60 === 0) console.log(r) }
console.log(sum);
// The callee empties the list that its arguments come from.
const shared = []; const take = function (...r) { shared.length = 0; churn(50); return r.map(x => x.k).join() }, take2 = function () { shared.length = 0; churn(50); let s = ""; for (let i = 0; i < arguments.length; i++) s += arguments[i].k; return s };
for (let i = 0; i < 80; i++) { for (let j = 0; j < 12; j++) shared.push(box(i + j)); hash([() => take(...shared), () => take.apply(null, shared), () => take2(...shared), () => take2.apply(null, shared), () => Reflect.apply(take2, null, shared)][i % 5]()) } console.log(sum);
// Loose writes, whose value is new, on objects that change their form with them.
class F { constructor(i) { this.i = i } } const put = (o, k, v) => { o[k] = v }, putx = (o, v) => { o.fresh = v };
for (let i = 0; i < 300; i++) { const o = [new F(i), { a: i }, [i, 1], () => i, new Map, /x/, Object.create(null), new Error("e"), new Uint8Array(2), new F(i)][i % 10]; put(o, "n" + i % 7, box(i)); putx(o, box(i + 1)); put(o, "q", mk(i)); churn(15); hash(o["n" + i % 7].k + o.fresh.k + typeof o.q + Object.keys(o).length); delete o["n" + i % 7]; hash(Object.keys(o).length + String("fresh" in o)) } console.log(sum);
// What is remembered about prototypes that are gone, with new ones in their place.
const look = o => o.where, has = o => "where" in o, inst = (o, c) => o instanceof c;
for (let i = 0; i < 400; i++) { let P = function () { }; if (i % 3) P.prototype = { where: "p" + i, n: i }; else P.prototype.where = i; const o = Object.create(P.prototype), q = new P; hash(look(o) + String(has(o)) + inst(o, P) + inst(q, P) + inst(o, F)); if (i % 4 === 0) P.prototype = { nowhere: 1 }; hash(String(inst(o, P)) + look(new P) + has(new P)); P = null; churn(9) } console.log(sum);
// Getters that hand on, whose target is only led to by them.
const exp = i => { const from = { x: box(i), get y() { return this.x } }; const to = {}; Object.defineProperty(to, "x", { get: function (k) { return this[k] }.bind(from, "x"), enumerable: true, configurable: true }); return Object.defineProperty({}, "x", { get: () => to.x }) }; const X = o => o.x.k;
for (let i = 0; i < 300; i++) { const e = exp(i); hash(X(e)); churn(6); hash(X(e)) } console.log(sum);
// Texts that are put together, cut, and used as names.
const plus = (a, b) => a + b, cat = (a, b, c) => `${a}:${b}:${c}`, at = (o, k) => o[k]; let t = "";
for (let i = 0; i < 500; i++) { t = plus(t, i % 3 ? "a" + i : i); if (t.length > 200) t = t.slice(50); const o = {}; const k = cat(t.length, i, t.slice(0, 5)); o[k] = i; hash(at(o, cat(t.length, i, t.slice(0, 5)))); churn(3) } console.log(sum, t.length);
// At the top, with something that only the wait leads to.
const later = i => new Promise(r => queueMicrotask(() => { churn(30); r(box(i)) })); let w = ""; for (let i = 0; i < 20; i++) w += (await later(i)).k + (await box(i)).k; console.log(w.length);
const thenable = await { then(f) { churn(20); f(box(5)) } }; console.log(thenable.k); try { await Promise.reject(new Error("no " + churn(5))) } catch (e) { console.log(e.message) }
