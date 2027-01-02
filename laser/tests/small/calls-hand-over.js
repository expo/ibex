// Compiled code that can't go on, in the middle of everything, and loops that go on compiled. What is right is the same whoever does it.
const log = (...a) => console.log(...a.map((x) => typeof x === 'string' ? x : JSON.stringify(x)));
class P { constructor(x, y) { this.x = x; this.y = y; } len() { return this.x * this.x + this.y * this.y; } get sum() { return this.x + this.y; } set both(v) { this.x = this.y = v; } }
class Q extends P { constructor(x, y, z) { super(x, y); this.z = z; } len() { return super.len() + this.z; } get sum() { return super.sum + this.z; } }
const add = (a, b) => a + b;
function work(o, n) { let s = 0; for (let i = 0; i < n; i++) { s += o.len(); o.x = (o.x + 1) % 5; s = add(s, i); } return s; }
for (let i = 0; i < 40; i++) work(new P(i, 2), 10);
log(work(new P(1, 2), 50), work(new Q(1, 2, 3), 50));
// the forms change: a name more, a name less, a text in place of a number, a getter, a proxy
const odd = [new P(1, 2), Object.assign(new P(1, 2), { w: 1 }), (() => { const p = new P(1, 2); delete p.y; p.y = 7; return p; })(), new P('3', 4), new P(1.5, 2), Object.defineProperty(new P(0, 1), 'x', { get() { return 3; }, set() { }, configurable: true }), new Proxy(new P(2, 2), {}), new Proxy(new P(2, 2), { get(t, k, r) { return k === 'y' ? 10 : Reflect.get(t, k, r); } }), { x: 1, y: 2, len() { return 5; } }, Object.create(new P(6, 6))];
for (const o of odd) log(work(o, 20), typeof o.x, o.sum === undefined ? 'none' : o.sum);
// numbers that don't stay whole, and sums that become texts, in a loop with a lot of registers
function mixed(l) { let a = 0, b = 1, c = 2, d = 3, e = 'e', f = null, g = [1], h = { h: 1 }, k = 0.5; for (let i = 0; i < l.length; i++) { a += l[i]; b ^= l[i]; c = Math.imul(c, 3) + l[i]; if (i % 7 === 0) d = l[i]; if (i % 11 === 0) e += i; f = g; g = [i, f.length]; h = { h: h.h + 1, i }; k *= 1.01; } return [a, b, c, d, e, f, g, h, Math.round(k * 1e6)]; }
const list = Array.from({ length: 60 }, (_, i) => i * 3);
log(mixed(list)); log(mixed(list)); list[30] = 0.5; log(mixed(list)); list[31] = 'text'; log(mixed(list)); list[32] = undefined; log(mixed(list)); list[33] = { valueOf() { return 100; } }; log(mixed(list)); delete list[34]; log(mixed(list)); list[10] = 2147483647; log(mixed(list)); list[1] = -0; log(mixed(list));
// what goes wrong inside of a `try`, in the middle of an expression, with values that are still needed
function risky(o, i) { const t = [i, 'k' + i]; try { return [t, o.a.b.c + i, t].length + (o.a.f ? o.a.f(i) : 0); } catch (e) { return [e.name, t, i]; } finally { t.push('f'); } }
const good = { a: { b: { c: 1 } } };
for (let i = 0; i < 100; i++) risky(good, i);
log(risky(good, 1), risky({ a: null }, 2), risky({}, 3), risky({ a: { b: { c: 1 }, f(i) { throw new TypeError('x' + i); } } }, 4), risky({ a: { b: { get c() { throw new RangeError('c'); } } } }, 5));
// constructors that give up in the middle: before `super`, behind it, and in a field
class R { constructor(o) { this.a = o.v; this.b = o.w.x; this.c = [this.a]; } }
class S extends R { f = this.a + 1; constructor(o) { const before = o.v + o.w.x; super(o); this.d = before; this.e = this.b + o.last; } }
class T extends S { constructor(o) { super(o); if (o.give) return o.give; } }
const o1 = { v: 1, w: { x: 2 }, last: 3 };
for (let i = 0; i < 60; i++) { new R(o1); new S(o1); new T(o1); }
for (const o of [o1, { v: 'a', w: { x: 'b' }, last: 'c' }, { v: 1.5, w: { x: 2 } }, { get v() { return 9; }, w: { get x() { return 8; } }, last: { valueOf() { return 7; } } }, { v: 1, w: { x: 2 }, last: 3, give: { given: 1 } }, new Proxy({ v: 4, w: { x: 5 }, last: 6 }, {})]) log(new R(o), new S(o), new T(o));
try { new S({ v: 1 }); } catch (e) { log(e.name); }
// a class whose parent is changed while the program runs, and one that is only known at run time
class U extends P { constructor(...a) { super(...a); this.u = 1; } } const makeU = () => new U(1, 2); for (let i = 0; i < 50; i++) makeU();
Object.setPrototypeOf(U, class V { constructor(a) { this.v = a; } }); log(makeU(), makeU().len ? 'has len' : 'no len');
const mix = (B) => class extends B { constructor(...a) { super(...a); this.mixed = a.length; } more() { return 'more' + (super.len ? super.len() : ''); } }; for (const B of [P, Q, Object, Map, Array, class { }]) { const m = new (mix(B))(B === Map ? null : 3); log(m, m.more(), m.mixed); }
// a function that is overwritten between calls, and one that is called with everything
let later = (x) => x + 1; const uses = (n) => { let s = 0; for (let i = 0; i < n; i++) s += later(i); return s; }; log(uses(100)); later = (x) => 'n' + x; log(uses(3)); later = Math.sqrt; log(uses(5)); later = { valueOf() { return 1; } }; try { uses(1); } catch (e) { log(e.name); } later = async (x) => x; log(uses(1)); later = class { }; try { uses(1); } catch (e) { log(e.name); } later = add.bind(null, 100); log(uses(10));
// calls in calls that are timed against each other: the same function with objects of several forms, over and over
function area(s) { let t = 0; for (let i = 0; i < s.pts.length; i++) t += s.pts[i].x * (s.k || 1) + (s.next ? area(s.next) : 0); return t; }
const forms = [{ pts: [{ x: 1 }], k: 2 }, { k: 3, pts: [{ y: 1, x: 2 }, { x: 3 }] }, { pts: [{ x: 0.5, z: 1 }], next: { pts: [{ x: 7 }], k: 0 } }, { q: 1, pts: [], k: 1 }, { pts: [{ x: 4 }, { get x() { return 5; } }], k: 1 }];
let total = 0; for (let i = 0; i < 6000; i++) total += area(forms[(i * 7) % 5]); log(total);
// getters that a place finds by the header, on the prototype, on the prototype of that, and own ones, with one that comes later
class G { get g() { return this.v; } get h() { return this.g + 1; } } class H extends G { get g() { return super.g * 2; } } const readG = (o) => o.g + o.h; const gs = [new G(), new H(), { g: 1, h: 2 }, Object.create(new H())]; gs.forEach((g, i) => { g.v = i + 1; }); let gsum = 0; for (let i = 0; i < 400; i++) gsum += readG(gs[i & 3]); log(gsum); Object.defineProperty(H.prototype, 'h', { get() { return 1000; } }); log(readG(gs[1]), readG(gs[3])); delete H.prototype.g; log(readG(gs[1])); Object.defineProperty(G.prototype, 'g', { value: 5 }); log(readG(gs[1]), readG(gs[0]));
const key = Symbol('key'), boundGetter = Object.defineProperty({}, 'p', { get: function () { return this[key]; }.bind({ [key]: 'found' }) }); log(boundGetter.p); let bl; const loop = { get p() { return bl; } }; log(loop.p === undefined);
// the arguments: fewer, more, and `arguments` that is linked to nothing
function args(a, b, c = a, ...d) { return [a, b, c, d, arguments.length]; } for (let i = 0; i < 30; i++) args(i, i); log(args(), args(1), args(1, 2, 3, 4, 5), args(...'abcdefg'), args.length);
