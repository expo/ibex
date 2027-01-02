// Classes: fields, private names, accessors, static parts, inheritance from built-in ones, super.
class A { x = 1; #p = 2; static s = "st"; static #count = 0; y = this.x + 1; ["z" + 1] = 3; constructor(v) { this.v = v; A.#count++ } get p() { return this.#p } set p(v) { this.#p = v } static get count() { return A.#count } #priv(n) { return n + this.#p } call(n) { return this.#priv(n) } static make() { return new this(9) } static { this.block = this.s + "!" } has(o) { return #p in o } toString() { return `A(${this.v})` } }
const a = new A(5); a.p = 10; console.log(a, a.p, a.call(1), A.count, A.block, `${a}`, a.has(a), a.has({}), A.make().v, Object.keys(a));
class B extends A { x = 100; constructor(v) { super(v * 2); this.w = super.toString() } get p() { return super.p + 1 } set p(v) { super.p = v } toString() { return "B:" + super.toString() } static make() { return super.make().toString() } }
const b = new B(3); console.log(b.x, b.y, b.v, b.w, b.p, `${b}`, B.make(), B.s, b instanceof A, Object.getPrototypeOf(B) === A, B.name, B.length);
b.p = 7; console.log(b.p, a.p);
class L extends Array { sum() { return this.reduce((x, y) => x + y, 0) } get last() { return this[this.length - 1] } }
const l = L.from([1, 2, 3]); l.push(4); console.log(l.sum(), l.last, l.length, l instanceof L, l.map(x => x * 2) instanceof L, l.map(x => x * 2).sum(), Array.isArray(l), l);
class M extends Map { constructor(e) { super(e); this.hits = 0 } get(k) { this.hits++; return super.get(k) ?? "none" } }
const m = new M([[1, "a"]]); console.log(m.get(1), m.get(2), m.hits, m.size, m instanceof Map, m);
class NoCtor extends B {} console.log(new NoCtor(4).v, new NoCtor(1) instanceof A);
try { a.nope() } catch (e) { console.log(e.name) }
try { A() } catch (e) { console.log(e.name + ": " + e.message) }
try { new (class extends A { constructor() { this.x = 1 } })() } catch (e) { console.log(e.name + ": " + e.message) }
try { A.prototype.call.call({}, 1) } catch (e) { console.log(e.name) }
const C = class Named { static who() { return Named.name } }; console.log(C.who(), C.name, new C());
const make = (n) => class { static n = n; get() { return n } }; console.log(new (make(7))().get(), make(3).n, make(1) === make(1));
class Lazy { static #inst; static get() { return Lazy.#inst ??= new Lazy() } } console.log(Lazy.get() === Lazy.get());
const mix = (Base) => class extends Base { mixed() { return "mixed " + this.v } }; console.log(new (mix(A))(1).mixed());
class Arrow { constructor() { this.f = () => this } } const ar = new Arrow(); console.log(ar.f() === ar, ar.f.call(null) === ar);
class D extends A { constructor() { const f = () => super(8); f(); this.g = () => super.toString() } } console.log(new D().v, new D().g());
class Early extends A { constructor(n) { if (n) super(1); else super(2); } fld = "set" } console.log(new Early(1).v, new Early(0).v, new Early(0).fld);
console.log(typeof A, A.prototype.constructor === A, Object.getOwnPropertyNames(A.prototype), Object.getOwnPropertyDescriptor(A.prototype, "p").set !== undefined, JSON.stringify(Object.getOwnPropertyDescriptor(A, "s")));
function Old(x) { this.x = x } Old.prototype.get = function () { return this.x }; Old.prototype.k = 5; const old = new Old(4); console.log(old.get(), old.k, old instanceof Old, old, Object.keys(old));
class FromOld extends Old { get() { return super.get() * 10 } } console.log(new FromOld(2).get());
function Sub(x) { Old.call(this, x); this.y = 1 } Sub.prototype = Object.create(Old.prototype); Sub.prototype.constructor = Sub; console.log(new Sub(3).get(), new Sub(3) instanceof Old);
function NT() { return new.target === undefined ? "call" : new.target.name } console.log(NT(), new (class { constructor() { this.t = new.target.name } })().t);
class Sym { static [Symbol.hasInstance](x) { return x === 1 } get [Symbol.toStringTag]() { return "Tagged" } [Symbol.toPrimitive](h) { return h == "number" ? 42 : "prim " + h } } const sy = new Sym(); console.log(1 instanceof Sym, sy instanceof Sym, String(sy), +sy, sy + "", Object.prototype.toString.call(sy));
const priv = new (class { #a = 1; #b = { c: [1] }; inc() { this.#a++; this.#b.c.push(this.#a); this.#a **= 2; return [this.#a, this.#b?.c] } })(); console.log(priv.inc(), priv.inc());
class Acc { static #v = 0; static get v() { return this.#v } static set v(x) { this.#v = x * 2 } } Acc.v = 4; Acc.v += 1; console.log(Acc.v);
