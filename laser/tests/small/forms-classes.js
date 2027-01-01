let seed = 1;
const luck = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff; return (seed >>> 8) % n; };
const one = (l) => l[luck(l.length)];
const any = (x) => x;
let sum = 0, lines = 0;
const S1 = Symbol('one'), S2 = Symbol('two');
const bare = (x) => Array.isArray(x) && !Object.keys(x).some((k) => +k >= 0); // Node is wrong about whether a list without elements is frozen
const show = (x, deep = 2) => {
  if (typeof x === 'number') return Object.is(x, -0) ? '-0' : '' + x;
  if (typeof x === 'string') return JSON.stringify(x);
  if (typeof x === 'bigint') return x + 'n';
  if (typeof x === 'symbol') return x.toString();
  if (typeof x === 'function') return 'fn ' + x.name;
  if (x === null || typeof x !== 'object') return '' + x;
  if (deep === 0) return Array.isArray(x) ? 'list ' + x.length : 'object';
  let s = Array.isArray(x) ? '[' : '{';
  for (const k of Reflect.ownKeys(x)) {
    if (k === 'stack' || k === 'callee') continue;
    const d = Object.getOwnPropertyDescriptor(x, k);
    s += (typeof k === 'symbol' ? k.toString() : k) + (d.writable === false ? '!' : '') + (d.enumerable ? '' : '~') + (d.configurable ? '' : '#') + (d.get || d.set ? '<' + (d.get ? 'g' : '') + (d.set ? 's' : '') + '>' : '') + ':' + show(d.get ? d.get.call(x) : d.value, deep - 1) + ' ';
  }
  if (x instanceof Map || x instanceof Set) for (const e of x) s += show(e, deep - 1) + ' ';
  return s + (bare(x) ? '' : Object.isFrozen(x) ? 'F' : Object.isSealed(x) ? 'S' : Object.isExtensible(x) ? '' : 'N') + (Array.isArray(x) ? ']' : '}');
};
const all = (x) => {
  let s = show(x);
  if (x !== null && typeof x === 'object') {
    s += ' keys ' + Object.keys(x).join() + ' in '; for (const k in x) s += k + ','; s += ' json ' + trying(() => JSON.stringify(x));
    const copy = { ...x }; s += ' copy ' + Object.keys(copy).join() + ' entries ' + show(Object.entries(x), 3);
  }
  return s;
};
const add = (s) => { for (let i = 0; i < s.length; i++) sum = (Math.imul(sum, 31) + s.charCodeAt(i)) | 0; };
const say = (...l) => { const s = l.join(' '); add(s); lines++; for (let i = 0; i < s.length; i += 160) console.log(s.slice(i, i + 160)); };
const trying = (f) => { try { return show(f()); } catch (e) { return e.constructor.name.replace('DOMException', 'Error'); } };
// Classes, and functions that are used as classes, whose prototypes, static properties and parents change before, between and after the objects that they make.
class A { static count = 0; static make(n) { return new this(n); } static get twice() { return this.count * 2; } constructor(n) { this.n = n; A.count++; } get half() { return this.n / 2; } set half(v) { this.n = v * 2; } plus(k) { return this.n + k; } ['com' + 'puted']() { return 'c' + this.n; } static #secret = 5; static secret() { return A.#secret; } }
class B extends A { constructor(n, m) { super(n); this.m = m; } plus(k) { return super.plus(k) * 10; } static make(n) { return super.make(n); } get half() { return super.half + 1; } }
class C extends B { extra = 'field'; #own = 1; own() { return ++this.#own; } static has(x) { return #own in x; } }
class N extends null { static s = 1; static t() { return 'null'; } }
const names = (f) => Reflect.ownKeys(f).filter((k) => k !== 'arguments' && k !== 'caller').map((k) => { const d = Object.getOwnPropertyDescriptor(f, k); return String(k) + (d.writable ? 'w' : '') + (d.enumerable ? 'e' : '') + (d.configurable ? 'c' : '') + (d.get ? 'g' : ''); }).join();
say(names(A), names(A.prototype), names(B), names(B.prototype), names(C), names(C.prototype), names(N), names(N.prototype));
say(trying(() => new N()), N.t(), N.s, Object.getPrototypeOf(N.prototype), Object.getPrototypeOf(N) === Function.prototype);
say(show(A.make(3)), show(B.make(4)), B.make(5) instanceof B, new B(6, 7).plus(1), new B(6, 7).half, new C(1, 2).own(), C.has(new C(1, 2)), C.has(new B(1, 2)), A.count, B.count, A.twice, C.twice, A.secret(), trying(() => B.secret()));
say(A.prototype.constructor === A, B.prototype.constructor === B, Object.getPrototypeOf(B) === A, Object.getPrototypeOf(C.prototype) === B.prototype, A.name, A.length, B.length, new C(1).constructor.name, A.prototype.plus.name, Object.getOwnPropertyDescriptor(A.prototype, 'half').get.name, A.prototype.computed.name);
say(trying(() => { A.prototype = {}; return A.prototype === {}; }), trying(() => { 'use strict'; A.prototype = 1; }), trying(() => { class X extends any(5) {} }), trying(() => { class X extends any({}) {} }), trying(() => { const f = () => 1; class X extends f {} }), trying(() => { function F() {} F.prototype = 3; class X extends F {} }));
say(trying(() => { const k = any('prototype'); class X { static [k]() {} } }), trying(() => { const k = any('constructor'); class X { [k]() { return 1; } } return new X().constructor(); }), trying(() => { const k = any('name'); class X { static [k]() { return 'n'; } } return X.name(); }), trying(() => A(1)), trying(() => { class X { constructor() { return any(1); } } return typeof new X(); }), trying(() => { class X extends A { constructor() { } } return new X(); }));
// Classes that are made again and again, each with what it captures.
const mixed = (Base, tag) => class extends Base { get tag() { return tag; } static tag = tag; [tag + '!']() { return tag + this.n; } static ['s' + tag]() { return tag; } };
const made = []; for (let i = 0; i < 6; i++) { const M = mixed(one([A, B, C, Object, Map, Array, made[0] ?? A]), 't' + i); made.push(M); const o = new M(i); say(i, o.tag, M.tag, typeof o['t' + i + '!'], M['st' + i](), names(M), names(M.prototype), o instanceof M, show(o, 1)); }
const symbols = { get: 0 }; class Y { get [Symbol.toStringTag]() { return 'Yes'; } static [Symbol.hasInstance](x) { symbols.get++; return x === 1; } *[Symbol.iterator]() { yield 1; yield* [2, 3]; } [Symbol.toPrimitive](h) { return h === 'number' ? 42 : h; } }
say(String(Object.prototype.toString.call(new Y())), 1 instanceof Y, new Y() instanceof Y, [...new Y()], +new Y(), `${new Y()}`, new Y() + '', symbols.get, names(Y), names(Y.prototype));
// Functions as classes.
function Old(a) { this.a = a; if (a > 50) this.big = true; } Old.prototype.get = function () { return this.a; }; Old.prototype.kind = 'old'; Old.prototype.count = 0; Object.defineProperty(Old.prototype, 'acc', { get() { return -this.a; }, set(v) { this.a = v; }, configurable: true }); Old.stat = function () { return this === Old; };
function Next(a, b) { Old.call(this, a); this.b = b; } Next.prototype = Object.create(Old.prototype); Next.prototype.constructor = Next; Next.prototype.get = function () { return Old.prototype.get.call(this) + this.b; };
function Plain() {} Plain.prototype = { constructor: Plain, m() { return 'plain ' + Object.keys(this).join(); }, v: 1 };
function Late(x) { this.x = x; }
const olds = () => { const l = []; for (let i = 0; i < 8; i++) { l.push(new Old(i * 10), new Next(i, i + 1), new Plain(), new Late(i)); } return l; };
const look = (l) => { let s = ''; for (const o of l) { s += show(o, 1) + show(o.kind) + (o.get ? o.get() : '') + show(o.acc) + (o.m ? o.m() : '') + show(o.late, 1) + (o.constructor ? o.constructor.name : 'none') + (o instanceof Old) + (o instanceof Next) + Object.keys(o).join(); for (const k in o) s += ' ' + k; } return s; };
const first = olds(); say(look(first)); Late.prototype.late = function () { return this.x; }; say(look(first)); first[0].acc = 77; first[1].kind = 'mine';
const STEPS = [
  () => { Old.prototype.get = function () { return 'new ' + this.a; }; }, () => { Next.prototype.get = Old.prototype.get; }, () => { Old.prototype.kind = 5; }, () => { delete Old.prototype.kind; }, () => { Old.prototype.added = () => 1; }, () => { Late.prototype = { late: 3, ['1']: 'one' }; }, () => { Plain.prototype.m = function () { return 'm2'; }; },
  () => { Object.defineProperty(Old.prototype, 'a', { set(v) { this._a = v; }, get() { return this._a + 0.5; }, configurable: true }); }, () => { delete Old.prototype.a; }, () => { Object.setPrototypeOf(Next.prototype, Plain.prototype); }, () => { Next.prototype = new Old(3); }, () => { Object.freeze(Plain.prototype); }, () => { Late.prototype = null; }, () => { Late.prototype = any(5); },
  () => { Object.setPrototypeOf(Next.prototype, Old.prototype); }, () => { Old.prototype[S1] = 'sym'; }, () => { Next.prototype.constructor = Object; }, () => { A.prototype.plus = function (k) { return 'p' + k; }; }, () => { delete B.prototype.plus; }, () => { A.count = 'text'; }, () => { delete A.count; }, () => { A.prototype.fresh = 1; }, () => { Object.defineProperty(B.prototype, 'half', { value: 9 }); }, () => { A.make = null; }, () => { Object.setPrototypeOf(B, null); }, () => { B.prototype.constructor = 3; },
];
for (let round = 0; round < 60; round++) {
  const before = olds(); const bs = [new A(round), trying(() => show(new B(round, 1))), trying(() => show(new C(round, 2)))];
  const step = one(STEPS); add(trying(step)); say(round, look(before), look(olds()), show(bs, 2), trying(() => bs[0].plus(1)), show(A.count), show(bs[0].fresh), trying(() => new B(1, 2).plus(3)), trying(() => new C(1, 2).half), trying(() => A.make(1)), trying(() => show(Reflect.construct(A, [1], Old))), trying(() => show(Reflect.construct(Old, [1], C), 1)));
}
say(names(Old), names(Next), names(Late), names(Old.prototype), Old.stat(), String(Old).slice(0, 12), Old.length);
// Only the class that is being made still knows what it extends, and asking that for its prototype makes a lot of garbage, throws, or gives something else.
const litter = () => { let l = []; for (let i = 0; i < 40; i++) l = [l, { i }, 'g' + i]; return l.length; };
const strange = (i, what) => { const up = class { who() { return 'up' + i; } static also() { return 'also' + i; } }; return new Proxy(up, { get(t, k, r) { if (k === 'prototype') { litter(); if (what === 1) throw new RangeError('no'); if (what === 2) return 5; if (what === 3) return null; if (what === 4) return { who: () => 'other' + i, i }; } return Reflect.get(t, k, r); } }); };
let found = ''; for (let i = 0; i < 25; i++) found += trying(() => { const name = 'm' + i, made = { made: i }; class X extends strange(i, i % 5) { [name]() { return made.made + name; } static ['s' + litter() + i]() { return made; } get ['g' + i]() { return super.who ? super.who() : 'none'; } } litter(); const x = Object.create(X.prototype); return x[name]() + x['g' + i] + X.also() + show(X['s3' + i](), 1) + Object.getOwnPropertyNames(X).join() + Object.getOwnPropertyNames(X.prototype).join(); }) + ';';
say(found);
function Older(a) { this.a = a; } Object.defineProperty(Older, 'prototype', { value: { say() { return 'old' + this.a; } } }); class Newer extends Older { constructor(a) { super(a); litter(); } more() { return super.say() + litter(); } } say(new Newer(3).more(), new Newer('x').more());
