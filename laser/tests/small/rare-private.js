// Private names of all kinds, in chains of classes, on the wrong object, static, `#x in o`.
"use strict";
const out = []; const log = (...a) => { out.push(a.map(String).join(" ")); };
const told = (e) => { if (!(e instanceof Error)) return "threw " + String(e); const m = /^(Cannot (read|set) properties of .* \((reading|setting) '[^#]*|Cannot access '.*|Cannot delete property '[^']*'|Assignment to constant.*|\w+ is not defined)/.exec(e.message); return e.constructor.name + (e.constructor === Error ? ": " + e.message : m ? ": " + m[0] : ""); };
const churn = (n = 200) => { let a = []; for (let i = 0; i < n; i++) a.push({ i, s: "x" + i }); return a.length; };
const say = (r) => typeof r === "object" && r !== null ? JSON.stringify(r) : String(r);
const attempt = (name, f) => { let r; try { r = f(); } catch (e) { r = told(e); } log(name, "=>", say(r)); };
const drive = (name, make, send = (v, i) => v) => { let g; try { g = make(); let r = g.next(), i = 0; while (!r.done) { log(name, "yields", say(r.value)); churn(300); r = g.next(send(r.value, i++)); } log(name, "gives", say(r.value)); } catch (e) { log(name, "threw", told(e)); } };
class A {
  #f = "f" + churn(); #n = 1; #u; static #s = "s" + churn(); static #count = 0; #fn = () => this.#f; [("comp" + 1)] = this.#n + 1;
  #m() { churn(); return "m" + this.#f; } get #g() { return "g" + this.#n; } set #g(v) { log("set #g", v); this.#n = v; } get #ro() { return "ro"; } set #wo(v) { this.#u = v; } static #sm() { return "sm" + this.#s; } static get #sg() { return ++A.#count; } static set #sg(v) { A.#count = v; }
  *#gen() { yield this.#n; yield* [this.#f]; } async #as() { return this.#f; }
  read(k) { return { f: () => this.#f, n: () => this.#n, u: () => this.#u, m: () => this.#m(), g: () => this.#g, ro: () => this.#ro, wo: () => this.#wo, fn: () => this.#fn(), mm: () => this.#m === this.#m, gen: () => [...this.#gen()], fname: () => this.#fn.name + "|" + this.#m.name }[k](); }
  write(k, v) { return { f: () => this.#f = v, g: () => this.#g = v, ro: () => this.#ro = v, wo: () => this.#wo = v, m: () => this.#m = v, add: () => this.#n += v, inc: () => this.#n++, pre: () => ++this.#n, dec: () => this.#g--, exp: () => this.#n **= v, or: () => this.#u ||= v, nul: () => this.#u ??= v, and: () => this.#n &&= v, pat: () => { [this.#n, this.#g, ...this.#u] = v; return this.#u; }, obj: () => { ({ a: this.#f, ...this.#u } = v); return this.#u; }, text: () => this.#f += v }[k](); }
  static of(o, k) { return { f: () => o.#f, m: () => o.#m, g: () => o.#g, set: () => o.#f = 1, setg: () => o.#g = 1, setm: () => o.#m = 1, call: () => o.#m(), opt: () => o?.#f, optcall: () => o?.#m(), s: () => o.#s, sm: () => o.#sm(), sg: () => o.#sg, ssg: () => o.#sg = 5, up: () => o.#n++ }[k](); }
  static has(o) { return [#f in o, #m in o, #g in o, #s in o, #sm in o, #wo in o].map(Number).join(""); } static in1(o) { return #f in o; }
  as() { return this.#as(); }
}
class B extends A { #f = "B's own"; #n = 100; own() { return this.#f + this.#n; } both() { return this.#f + this.read("f"); } }
class C extends B { #f = "C's own"; static #s = "C"; mine() { return this.#f; } static st() { return this.#s; } }
for (const [name, o] of [["a", new A()], ["b", new B()], ["c", new C()]]) {
  for (const k of ["f", "n", "u", "m", "g", "ro", "wo", "fn", "mm", "gen", "fname"]) attempt(name + " read " + k, () => o.read(k));
  for (const [k, v] of [["f", "F"], ["g", 5], ["ro", 1], ["wo", undefined], ["or", null], ["nul", "nn"], ["m", 1], ["add", 3], ["inc"], ["pre"], ["dec"], ["exp", 2], ["and", 7], ["pat", [1, 2, 3, 4]], ["obj", { a: "aa", b: 1, c: 2 }], ["text", "more"], ["f", { big: 1 }]]) { attempt(name + " write " + k, () => o.write(k, v)); attempt(name + " after " + k, () => [o.read("f"), o.read("n"), o.read("u")]); }
}
const things = { A, B, C, a: new A(), b: new B(), c: new C(), plain: {}, proto: A.prototype, inh: Object.create(new A()), list: [], fn: () => 1, num: 5, text: "t", sym: Symbol("q"), big: 1n, proxy: new Proxy(new A(), {}), bool: true, map: new Map(), re: /x/ };
for (const n of Object.keys(things)) { attempt("has " + n, () => A.has(things[n])); for (const k of ["f", "m", "g", "set", "setg", "setm", "call", "opt", "optcall", "s", "sm", "sg", "ssg", "up"]) attempt(n + " " + k, () => { const r = A.of(things[n], k); return typeof r === "function" ? "function " + r.name : r; }); }
// the same class twice: other names
for (const v of [null, undefined]) for (const k of ["f", "m", "g", "set", "setg", "call", "opt", "optcall", "up"]) { let r; try { r = A.of(v, k); } catch (e) { r = e.constructor.name; } log(v, k, r); }
const make = () => class { #x = 1; static get(o) { return o.#x; } }; log(make().get.name);
// put on others by a constructor that gives something else
class Ret { constructor(o) { return o; } } class Stamp extends Ret { #s = "st" + churn(); #m() { return "sm" + this.#s; } get #a() { return this.#s; } static read(o) { return o.#s + o.#m() + o.#a; } static has(o) { return #s in o && #m in o; } }
const objs = { plain: { a: 1 }, list: [1, 2], fn() { }, frozen: Object.freeze({ z: 1 }), proxy: new Proxy({}, { get() { log("trap"); }, defineProperty() { log("trap"); return true; } }), map: new Map(), typed: new Uint8Array(2), re: /a/, date: new Date(0), args: (function () { return arguments; })(1), sealed: Object.preventExtensions([]), bound: churn.bind(null), cls: class { }, promise: Promise.resolve(1) };
for (const k of Object.keys(objs)) { attempt("stamp " + k, () => { new Stamp(objs[k]); return Stamp.read(objs[k]) + Stamp.has(objs[k]); }); attempt("stamp twice " + k, () => { new Stamp(objs[k]); }); attempt("keys " + k, () => Reflect.ownKeys(objs[k]).map(String).filter((x) => x !== "caller" && x !== "arguments")); }
class Field extends Ret { #only = 1; static r(o) { return o.#only; } } { const o = {}; new Field(o); attempt("twice field", () => new Field(o)); log(Field.r(o)); }
class Meth extends Ret { #only() { return 5; } static r(o) { return o.#only(); } } { const o = {}; new Meth(o); attempt("twice method", () => new Meth(o)); log(Meth.r(o)); }
class Acc extends Ret { get #only() { return 6; } static r(o) { return o.#only; } } { const o = {}; new Acc(o); attempt("twice accessor", () => new Acc(o)); log(Acc.r(o)); }
// too early, and in order
class Early { a = this.#has(); #late = 5; b = this.#late; #has() { return #late in this; } get() { return [this.a, this.b]; } } log(JSON.stringify(new Early().get()));
class Early2 { a = this.#late; #late = 5; } attempt("early", () => new Early2()); class Early3 { a = (this.#late = 1); #late = 5; } attempt("early set", () => new Early3());
class Base { constructor() { this.init(); } init() { } } class Der extends Base { #x = 1; init() { try { log(this.#x); } catch (e) { log(told(e)); } } } new Der();
{ let seen; try { class S { static #a = 1; static b = (seen = () => S.#a, S.#a++, S.#a); static { this.#a = "block" + this.#a; log(S.b, S.#a); } static c = this.#a; } log(S.c, seen()); } catch (e) { log(told(e)); } }
// nested classes: outer names seen, inner ones hide
class Out { #x = "outer x"; #y = "outer y"; inner() { const o = this; return new (class { #x = "inner x"; read() { return this.#x + o.#y; } wrong() { return o.#x; } }) } } attempt("nested", () => new Out().inner().read()); attempt("hidden", () => new Out().inner().wrong());
// the names of functions, a function from a field, and private methods as values
class Names { #a = () => 1; #b = function () { }; #c = class { }; #d() { } get #e() { return 1; } static names() { const n = new Names(); return [n.#a.name, n.#b.name, n.#c.name, n.#d.name]; } } log(JSON.stringify(Names.names()));
// optional chains, delete-like things, and calls with spreads
class Opt { #o = { m(...a) { return a.length + (this === undefined ? "u" : "t"); } }; #m(...a) { return [this instanceof Opt, ...a]; } go(x) { return [x?.#o.m(1, 2), x?.#o?.m?.(...[1, 2, 3]), x?.#m(...[4, 5])]; } none(x) { return x?.#o.m(log("never")); } tag() { return this.#m`a${1}`[0]; } } attempt("opt", () => { const o = new Opt(); return [o.go(o), String(o.none(null)), o.tag()]; });
// in generators with a yield in the middle
class G { #a = 1; #o = null; get #g() { return this.#a; } set #g(v) { log("setter", v); this.#a = v; }
  *run(other) { this.#a = yield "one"; this.#a += yield "two"; this.#g = yield "three"; this.#g += yield "four"; this.#o ??= { t: yield "five" }; [this.#a = yield "six", ...this.#o.l] = [yield "seven", yield "eight", 3]; this.#a &&= (yield "nine") + this.#a; const r = [#a in (yield "ten"), this.#a, this.#o]; (yield "eleven").#a = yield "twelve"; return r; } get a() { return this.#a; } }
{ const g = new G(), h = new G(); let at = 0; drive("private", () => g.run(), (v) => (at++, v === "ten" || v === "eleven" ? h : v === "seven" ? undefined : v + at)); log(g.a, h.a); drive("private wrong", () => g.run(), (v) => v === "ten" ? h : v === "eleven" ? {} : v); drive("private in 5", () => g.run(), () => 5); }
// held: the value on the way to a slow setter, the object while its value is made
class Held { #v; #list = []; set #slow(v) { churn(3000); this.#v = v; } get #slow() { churn(3000); return this.#v; } static go() { new Held().#slow = { t: "kept" + churn() }; const h = new Held(); (h.#slow = "text" + churn()).length; h.#slow += { toString() { churn(3000); return "!" + churn(); } }; return h.#slow; } static go2() { return new Held().#v = { a: churn(3000) + "v" }; } } attempt("held", () => Held.go()); attempt("held 2", () => Held.go2());
{ const many = []; for (let i = 0; i < 300; i++) { const o = i % 3 ? {} : []; new Stamp(o); many.push(o); } churn(5000); log(many.every((o) => Stamp.read(o) === "st200smst200st200")); }
new A().as().then((v) => { log("async", v); console.log(out.join("\n")); });
