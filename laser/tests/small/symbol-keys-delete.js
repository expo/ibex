// The same with deleting, objects as names, and subclasses whose parent gives an object.
const s = Symbol("k"); const o = { [s]: 1, a: 2 }; console.log(o[s], Object.keys(o).length, s in o, o); const k = { toString() { return "a" } }; console.log(o[k]); delete o[s]; console.log(s in o);
class A { constructor(x) { this.a = 1; if (x) return x } } class B extends A { constructor(x) { super(x); this.b = 2 } } class C extends B { constructor(x) { super(x); this.c = 3; this.d = this.b } }
const z = { q: 1 }; const c1 = new C(), c2 = new C(z); console.log(c1, c2, c2 === z, c1 instanceof C, c2 instanceof C); function many(n, ...l) { const c = new C(l[0]); return [n, c === l[0], l.length, c.d].join() } console.log(many(1, z, 3), many(2), many(3, { b: 9 }, 5, 6));
