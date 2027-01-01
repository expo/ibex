"use strict";
// A function goes on with its own captured variables, registers and `this` after a getter that a place met before with objects of other forms.
class A { constructor(x) { this.x = x } get v() { return this.x } } class B { constructor(x) { this.p = 0; this.x = x } get v() { return this.x * 2 } } class C { constructor(x) { this.q = 0; this.r = 1; this.x = x } get v() { return secret + this.x } }
class D { constructor(x) { this.a = 1; this.b = 2; this.c = 3; this.x = x } get v() { if (this.x < 0) throw new RangeError("below " + secret); return -this.x } } class E extends D { get v() { return super.v + 1 } }
let secret = 100;
function make(k, name) { let n = 0; return { sum(l) { let s = ""; for (const o of l) { const got = o.v; n += k; s += name + got + ":" + n + " "; } return s + this.tail; }, tail: "<" + name + ">", inner: (l) => l.map((o) => { const g = o.v; return () => name + g + k; }).map((f) => f()).join() }; }
// Objects of a class only get a form once there have been some.
let made = 0; for (let i = 0; i < 100; i++) for (const K of [A, B, C, D, E]) made += new K(i).x; console.log(made);
const l = [new A(1), new B(2), new C(3), new D(4), new E(5), { v: 6 }, new A(7), { get v() { return "own" } }], one = make(1, "one"), two = make(10, "two");
for (let i = 0; i < 5; i++) { console.log(one.sum(l), two.sum(l)); console.log(one.inner(l), two.inner(l)); }
function fail(o, k) { const tag = k + "!"; try { return o.v; } catch (e) { return tag + e.message + (() => tag + k)(); } }
for (let i = 0; i < 4; i++) console.log(l.concat(new D(-1), new E(-2)).map((o) => fail(o, i)).join(" "));
for (let i = 0; i < 100; i++) { const a = { v: i, w: 1 }, b = { w: 1, get v() { return "b" + one.tail } }; if (i > 97) console.log(one.sum([a, b, new A(i), new B(i)]), two.sum([b, a])); }
let depth = 0; class R { constructor() { this.z = 1 } get v() { return depth++ < 1500 ? this.v + 1 : 0 } } class R2 extends R { constructor() { super(); this.y = 1 } } console.log(new R().v, (depth = 0, new R2().v), l.map((o) => o.v).join());
