// All forms of `super`, compiled and not, and what stands around them.
const log = (...a) => console.log(...a.map((x) => typeof x === 'string' ? x : x === undefined ? 'undefined' : JSON.stringify(x)));
const tried = (f) => { try { return f(); } catch (e) { return e.name; } };
class A { static make() { return 'A.make ' + this.name; } static get tag() { return 'tag ' + this.name; } constructor(...a) { this.a = a; this.nt = new.target.name; } m(x) { return 'A.m' + x + this.a.length; } get g() { return 'A.g' + this.a.length; } set s(v) { this.sv = v; } }
class B extends A { static make() { return super.make() + super.tag; } constructor(x) { super(x, 2); this.b = 1; } m(x) { return super.m(x) + super['m'](x + 1) + [1].map((y) => super.m(y)); } get g() { return super.g + super['g']; } set s(v) { super.s = v + 1; } t() { super.fresh = 5; super['k' + 1] = 6; return [this.fresh, this.k1]; } }
class C extends B { }
class D extends C { constructor() { super(...[1, 2, 3]); } }
class E extends C { constructor(ok) { if (ok) super(1); } }
class F extends C { constructor() { super(1); super(2); } }
class G extends C { constructor() { const f = () => super(4); f(); this.late = 1; } }
class H extends C { constructor() { this.x = 1; super(); } }
class I extends C { constructor() { try { this.x; } catch (e) { super(e.name); } } }
class J extends C { constructor() { super(1); return undefined; } }
class K extends C { constructor() { return { odd: 1 }; } }
class L extends C { constructor() { return 1; } }
class M extends K { constructor() { super(); this.also = 2; } }
class N extends A { #p = 1; q = this.a.length; has(o) { return #p in o; } static { this.s = super.make(); } }
class O extends K { #p = 5; read() { return this.#p; } static read(o) { return o.#p; } }
for (let i = 0; i < 3; i++) for (const X of [A, B, C, D, E, F, G, H, I, J, K, L, M, N, O]) log(X.name, tried(() => new X(i)), tried(() => new X(0)), tried(() => Reflect.construct(X, [1], Array).constructor.name));
const b = new B(1); b.s = 1; log(b.m(1), b.g, b.t(), b.sv, B.make(), C.make(), C.tag, new N(1, 2).has(new N()), new N().has({}), N.s, tried(() => O.read(new O())), tried(() => O.read({})));
const o = { __proto__: { m() { return 'proto' + this.v; }, get g() { return this.v; } }, v: 1, m() { return super.m() + super.g + (super.none === undefined) + tried(() => super.none()); }, d() { return tried(() => { delete super.x; }); }, h: () => 1 };
log(o.m(), o.m.call({ v: 2 }), o.d(), { m: o.m }.m()); Object.setPrototypeOf(o, null); log(tried(() => o.m()));
class P1 { m() { return 'P1'; } } class P2 { m() { return 'P2'; } } class Q extends P1 { m() { return super.m(); } } const q = new Q(); let s = ''; for (let i = 0; i < 6; i++) { s += q.m(); if (i === 2) Object.setPrototypeOf(Q.prototype, P2.prototype); } log(s);
class R extends Array { constructor(...a) { super(...a); } sum() { return this.reduce((x, y) => x + y, 0); } map(f) { return super.map(f).concat([1]); } static of(...a) { return super.of(...a, 100); } } log(new R(1, 2, 3).sum(), new R(1, 2).map((x) => x * 2).sum(), R.of(1).sum(), R.from([1, 2]) instanceof R, new R(3).length);
class S extends Map { get(k) { return super.get(k) ?? 'none'; } set(k, v) { return super.set(k, [v]); } } log(new S([[1, 2]]).get(1), new S().get(1), new S([[1, 2]]).size);
class T extends Error { constructor(m) { super(m); this.name = 'T' + this.message; } } log(String(new T('x')), new T('y') instanceof Error, tried(() => { throw new T('z'); }));
class U extends Promise { constructor(f) { super(f); this.u = 1; } } log(U.resolve(1).u, new U(() => { }).then(() => { }) instanceof U);
class W extends Object { constructor(x) { super(x); this.w = x; } } log(new W([1]), Object.getPrototypeOf(new W(1)) === W.prototype); class X extends Uint8Array { constructor(n) { super(n); this[0] = 300; } get double() { return this[0] * 2; } } log(new X(2).double, new X(2).slice(0, 1) instanceof X); class Y extends Date { constructor() { super(0); } iso() { return super.toISOString(); } } log(new Y().iso()); class Z extends RegExp { exec(s) { const r = super.exec(s); if (r) r.z = 1; return r; } } log('abc'.replace(new Z('b'), 'x'), new Z('b').test('b'), new Z('b', 'g').flags);
const deep = (n) => { let K = class { constructor() { this.n = [new.target.k]; } who() { return 'w'; } }; for (let i = 0; i < n; i++) K = class extends K { static k = i; constructor() { super(); this.n.push(i); } who() { return super.who() + i; } }; return new K(); }; log(deep(8).n, deep(8).who());
for (const make of [() => { class A1 extends null { } return new A1(); }, () => { class A1 extends null { constructor() { super(); } } return new A1(); }, () => { class A1 extends undefined { } }, () => { const f = function () { }; f.prototype = 3; class A1 extends f { } }, () => { const f = function () { }; f.prototype = null; class A1 extends f { } return Object.getPrototypeOf(A1.prototype); }, () => { class A1 extends A { constructor() { super(); } } Object.setPrototypeOf(A1, Math.max); return new A1(); }, () => { class A1 extends A { } Object.setPrototypeOf(A1, null); return new A1(); }, () => { class A1 extends A { constructor() { super(Object.setPrototypeOf(A1, class { constructor(x) { this.now = 1; } })); } } return new A1(); }]) log(tried(make));
