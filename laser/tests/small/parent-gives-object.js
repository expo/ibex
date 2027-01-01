// Constructors of parents that give another object, new.target, and WeakMap keys that change.
class A { constructor(o) { this.a = 1; if (o) return o } } class B extends A { x = 5; constructor(o) { super(o); this.b = 2 } get s() { return this.a } }
const o = { z: 1 }; const b = new B(o); console.log(b === o, o, new B(null), new B(null).s);
function F() { return new.target === F } console.log(new F() instanceof F, F()); const w = new WeakMap(); const k = { q: 1 }; w.set(k, 7); k.later = 5; delete k.q; console.log(w.get(k), k);
const g = function h() { return h }; console.log(g() === g, new g() === g);
