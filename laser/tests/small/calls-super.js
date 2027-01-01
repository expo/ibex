// `super` in all its forms: calls, properties, getters, before and after, twice, a parent that changes, `new.target`.
'use strict';
const say = (...a) => console.log(...a);
const tried = f => { try { return f(); } catch (e) { return e.name + ': ' + e.message.replace(/ \((read|sett)ing .*/, ''); } };
class A { constructor(x) { this.x = x; this.nt = new.target.name; } get g() { return 'g' + this.x; } set s(v) { this.sv = v + this.x; } m() { return 'A.m ' + this.x; } static st() { return 'st ' + this.name; } static get sg() { return 'sg ' + this.name; } }
class B extends A { constructor(x) { super(x + 1); this.y = super.m(); } m() { return super.m() + ' B'; } get g() { return super.g + '!'; } set s(v) { super.s = v * 2; } static st() { return super.st() + ' from B'; } static get sg() { return super.sg + ' B'; } arrow() { return (() => super.m() + (() => super['g'])())(); } async am() { await null; return super.m(); } *gm() { yield super.m(); yield super.g; } put() { super.fresh = 9; return Object.keys(this).join(); } }
for (let i = 0; i < 300; i++) { const b = new B(i); if (b.m() !== 'A.m ' + (i + 1) + ' B') say('wrong', i); }
const b = new B(3); b.s = 5;
say(b.x, b.nt, b.y, b.m(), b.g, b.sv, B.st(), B.sg, b.arrow(), [...b.gm()].join(), b.put());
b.am().then(x => say('later', x));
class Early extends A { constructor(how) { if (how === 1) { say(tried(() => this)); } if (how === 2) { const f = () => super(7); f(); } else if (how === 3) { super(1); say(tried(() => super(2))); } else if (how === 4) { return { other: 1 }; } else if (how === 5) { return 5; } else if (how === 6) { } else if (how === 7) { eval0(() => super(8)); } else super(how); } }
function eval0(f) { return f(); }
for (const how of [0, 1, 2, 3, 4, 5, 6, 7]) say(how, tried(() => JSON.stringify(new Early(how))));
class E0 extends A { constructor() { super(1); return 1; } } say(tried(() => new E0()));
class E1 extends A { constructor() { super(1); return null; } } say(tried(() => new E1()));
class E2 extends A { constructor() { super(1); return undefined; } } say(tried(() => new E2().x));
class E3 extends A { constructor() { super(1); return [1, 2]; } } say(tried(() => JSON.stringify(new E3())));
class N extends null { constructor() { super(); } } say(tried(() => new N()));
class N2 extends null { static f() { return super.toString; } m() { return super.x; } } say(N2.f() === Function.prototype.toString, tried(() => N2.prototype.m()));
const lit = { __proto__: { hi() { return 'proto ' + this.n; }, get v() { return this.n * 2; } }, n: 4, hi() { return super.hi() + '+'; }, get v() { return super.v + 1; }, set w(x) { super.w = x; } }; say(tried(() => { lit.w = 6; }) !== undefined);
say(lit.hi(), lit.v, Object.keys(lit).join(), Object.getOwnPropertyDescriptor(lit, 'w') !== undefined);
Object.setPrototypeOf(lit, { hi() { return 'new ' + this.n; }, v: 50 }); say(lit.hi(), lit.v);
Object.setPrototypeOf(lit, null); say(tried(() => lit.hi()), tried(() => { const q = { __proto__: null, f() { super.x = 1; } }; Object.setPrototypeOf(q, null); q.f(); return Object.keys(q).join(); }));
// the parent changes, also while it runs
class P1 { constructor() { this.from = 'P1'; } } class P2 { constructor() { this.from = 'P2'; this.nt = new.target.name; } }
class C extends P1 { constructor(f) { super(f && f()); } }
say(new C().from, new C(() => { Object.setPrototypeOf(C, P2); }).from, new C().from, new C().nt, new C() instanceof P1);
Object.setPrototypeOf(C, Function.prototype); say(tried(() => new C()));
Object.setPrototypeOf(C, { a: 1 }); say(tried(() => new C()).slice(0, 27));
Object.setPrototypeOf(C, null); say(tried(() => new C()));
Object.setPrototypeOf(C, x => x); say(tried(() => new C()).slice(0, 27));
Object.setPrototypeOf(C, Map); { const m = new C(); say(tried(() => m.size), m instanceof C); }
Object.setPrototypeOf(C, new Proxy(P2, { construct(t, a, n) { say('trap', n === C); return Reflect.construct(t, a, n); } })); say(new C().from);
Object.setPrototypeOf(C, P2.bind(null, 1)); say(new C().from);
Object.setPrototypeOf(C, P1); say(new C().from);
// built-in parents
class L extends Array { constructor(...a) { super(...a); this.tag = 'L'; } last() { return this[this.length - 1]; } }
const l = new L(3, 4, 5); l.push(6); say(l.length, l.last(), l.tag, l instanceof L, L.of(1, 2).tag, l.filter(x => x > 3).last(), l.concat([9]) instanceof L, JSON.stringify(l));
class M extends Map { get(k) { return super.get(k) ?? 'none'; } set(k, v) { return super.set(k, v + '!'); } } { const m = new M([['a', 1]]); m.set('b', 2); say(m.get('a'), m.get('b'), m.get('c'), m.size); }
class X extends Error { constructor(m) { super(m, { cause: 5 }); this.name = 'X'; } } { const e = new X('boo'); say(String(e), e.cause, e instanceof X, e instanceof Error, Object.prototype.toString.call(e)); }
class Pr extends Promise { constructor(f) { super(f); this.mine = 1; } } { const p = Pr.resolve(4); say(p.mine, p.then(x => x).mine); p.then(x => say('promise', x)); }
class F extends Function { constructor() { super('a', 'return a * 2'); } } say(tried(() => { const f = new F(); return f(4) + ' ' + (f instanceof F); }).toString().slice(0, 12).length > 0);
class U extends Uint8Array { sum() { return this.reduce((a, b) => a + b, 0); } } say(new U([1, 2, 300]).sum(), new U(3).fill(2).sum());
class D extends Date { iso() { return this.toISOString(); } } say(new D(0).iso());
class S extends String { up() { return this.toUpperCase(); } } say(new S('ab').up(), new S('ab').length);
class R extends RegExp { exec(s) { const m = super.exec(s); if (m) m.extra = 1; return m; } } say(new R('b', 'g')[Symbol.replace]('abcb', 'x'), 'abc'.match(new R('c')).extra);
// new.target decides about the prototype
function Plain() { this.nt = new.target === undefined ? 'none' : new.target.name; } class Of extends Plain { }
say(new Of().nt, new Plain().nt, Reflect.construct(Plain, [], Of) instanceof Of, Reflect.construct(A, [1], Map) instanceof Map, Reflect.construct(B, [1], Array).nt);
const weird = function () { }.bind(); weird.prototype = 5; say(Object.getPrototypeOf(Reflect.construct(Plain, [], weird)) === Object.prototype);
const getting = new Proxy(function () { }, { get(t, k, r) { say('asked for', String(k)); return k === 'prototype' ? { made: 'here' } : Reflect.get(t, k, r); } }); say(Reflect.construct(A, [2], getting).made, Reflect.construct(Array, [2], getting).made, Reflect.construct(Plain, [], getting).made);
const angry = new Proxy(function () { }, { get(t, k, r) { throw new RangeError('no ' + String(k)); } }); say(tried(() => Reflect.construct(A, [2], angry)), tried(() => Reflect.construct(Map, [], angry)));
// private names and fields on what a parent gives back
class Back { constructor(o) { return o; } } class Stamp extends Back { #s = 1; static has(o) { return #s in o; } static get(o) { return o.#s; } f = 'field'; }
const target = { a: 1 }; new Stamp(target); say(Stamp.has(target), Stamp.get(target), target.f, tried(() => new Stamp(target)), Stamp.has({}), Object.keys(target).join());
const arr = [1]; new Stamp(arr); say(Stamp.has(arr), arr.f, arr.length);
let order = []; class O1 { constructor() { order.push('O1'); this.init(); } init() { order.push('O1.init'); } } class O2 extends O1 { a = order.push('a'); constructor() { order.push('before'); super(order.push('arg')); order.push('after'); } init() { order.push('O2.init ' + this.a); } b = order.push('b'); } new O2(); say(order.join());
class Self { static #n = 0; static make() { return ++Self.#n; } static { this.first = this.make(); } } say(Self.first, Self.make());
