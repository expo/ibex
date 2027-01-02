// Parents that look at how many arguments they got, and super without a parent.
class Base { constructor() { this.n = arguments.length; this.a = arguments[1] } } class Derived extends Base {} class More extends Derived { constructor() { super(1, 2); this.m = 1 } }
console.log(new Derived().n, new Derived(0, 1, 2).n, new Derived(0, 1, 2).a, new More().n);
class R { constructor(...l) { this.l = l } } class Q extends R { x = 1 } console.log(new Q(1, 2), new Q());
class A { constructor() { super.toString(); this.t = super.toString === Object.prototype.toString } dontDoThis() { super.makeBugs = 1 } static s() { return super.call === Function.prototype.call } } const a = new A(); a.dontDoThis(); console.log(a, A.s());
console.log(/(?:)/ === /(?:)/, /a/ !== /a/); const r1 = /b/, r2 = /b/; console.log(r1 === r2, r1 === r1, "abc".split(/b/), "a,b".split(/,/), "c,d".split(/,/));
class P { #p = 1; put(v) { this.#p = v; return this.#p } } for (const x of [15, "a", null, undefined, true, {}, new P()]) { try { console.log(P.prototype.put.call(x, 3)) } catch (e) { console.log(e.name) } }
