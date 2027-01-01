// What every class has itself, whatever its parents have
class A { static own = 1; static f() { return this.name + this.length; } constructor(a, b) { this.a = a; } }
class B extends A { constructor(a) { super(a); } } class C extends B {} class N { static name = "given"; static length = 7; } class M extends N {}
console.log(A.prototype === B.prototype, Object.getPrototypeOf(B.prototype) === A.prototype, B.prototype.constructor === B, C.prototype.constructor === C, B.f(), C.f(), A.f(), C.own);
console.log(N.name, N.length, M.name, M.length, C.name, C.length, Object.hasOwn(C, "own"), Object.hasOwn(M, "name"));
function Old(a) { if (new.target === Old) return new B(a); this.old = a; } Old.prototype = B.prototype; console.log(new Old(3) instanceof B, new Old(4).a);
for (const K of [A, B, C]) console.log(K.name, K.length, K.own, new K(5).a, K.prototype.isPrototypeOf(new C(1)));
