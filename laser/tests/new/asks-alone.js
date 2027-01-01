// Single operations that compiled code leaves to the interpreter: getters of all sorts, names that are symbols, and spreads.
const K = Symbol('k'), L = Symbol('l');
class Base { constructor(v) { this[K] = v; this[L] = null; this.n = 0; } get twice() { this.n++; return this[K] * 2; } }
class More extends Base { constructor(v) { super(v); const that = this; let props = { v }; Object.defineProperty(this, 'props', { get() { that.n++; return props; }, set(p) { props = p; } }); this.x = v; } go(k) { return this.props.v + this.x + this[k]; } }
const setK = (o, v) => { o[K] = v; }, getK = (o) => o[K], read = (o, k) => o[k];
let t = 0; for (let i = 0; i < 300; i++) { const m = new More(i); setK(m, i + 1); m.props = { v: i * 2 }; t += m.go('twice') + getK(m) + read(m, K) + read(m, 'props').v + m.n; } console.log(t);
const plain = { a: 1, get b() { return this.a + 1; }, get [K]() { return 'sym'; } }, ex0 = {}, child = Object.create(plain, { c: { get() { return this.b + this.a; }, enumerable: true } });
for (const k of ['a', 'b', 'c', 'd', K, L]) console.log(String(k), String(read(plain, k)), String(read(child, k)));
try { setK(child, 5); } catch (e) { console.log(e.name); } console.log(child[K], Object.getOwnPropertySymbols(child).length); child.a = 7; setK(ex0, 5); setK(ex0, 6); console.log(child.c, plain.c, ex0[K], Object.getOwnPropertySymbols(ex0).length);
const ex = {}; const names = { one: () => 1, two: () => ({ v: 2 }), three: () => undefined }; for (const k in names) Object.defineProperty(ex, k, { get: names[k], enumerable: true });
const all = (o) => { const l = []; for (const k in o) l.push(k, JSON.stringify(o[k])); return l.join(); }; console.log(all(ex), all({ ...ex }), all({ ...ex, two: 5 }), ex.three === undefined, 'three' in ex);
const frozen = Object.freeze({ [K]: 1 }); try { (function () { 'use strict'; setK(frozen, 2); })(); } catch (e) { console.log(e.name); } console.log(frozen[K]);
const thrower = { get bad() { throw new Error('no ' + this.id); }, id: 9 }; for (const f of [() => thrower.bad, () => read(thrower, 'bad'), () => ({ ...thrower })]) try { f(); } catch (e) { console.log(e.message); }
// A function with many variables that does one odd thing.
function wide(o, n) { let a = n, b = a + 1, c = b * 2, d = c - a, e = d ^ b, f = e + c, g = f % 7, h = g + a, i = h * b, j = i - c, s = 0; for (let q = 0; q < 5; q++) { const r = { ...o, q }, u = o.b, w = o[K]; s += r.a + u + (w === 'sym' ? 1 : 0) + (a + b + c + d + e + f + g + h + i + j) * q; [a, b] = [b, a]; } return s + a + b + c + d + e + f + g + h + i + j; }
for (const n of [1, 2.5, 100]) console.log(wide(plain, n), wide(child, n));
const opt = (a, b, c) => [a === undefined, b === null, c].join(); console.log(opt(), opt(1, null), opt.call(null, undefined, undefined, 3), [1, 2].map((x) => opt(x)).join('|'));
const px = new Proxy({ a: 1 }, { get(o, k) { return typeof k === 'symbol' ? 's' : k + '!'; } }); console.log(read(px, 'z'), read(px, K), px.y); const over = Object.create(px); console.log(over.q, read(over, K));
