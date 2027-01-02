// instanceof when classes, their parents and the ways to ask change in between.
class A {} class B extends A {} function F() {} function G() {}
const is = (x, C) => { try { return x instanceof C } catch (e) { return e.name } };
const l = [new A(), new B(), new F(), new G(), {}, null, 1, "s", Object.create(null), Object.create(B.prototype)];
const row = (C) => l.map((x) => +is(x, C) || is(x, C)).join(" ");
for (let i = 0; i < 3; i++) console.log(row(A), "|", row(B), "|", row(F), "|", row(Object));
F.prototype = G.prototype; console.log(row(F), "|", row(G));
Object.setPrototypeOf(B.prototype, G.prototype); console.log(row(A), "|", row(B), "|", row(G));
Object.defineProperty(B, Symbol.hasInstance, { value: (x) => x === 1, configurable: true }); console.log(row(B), "|", row(A));
delete B[Symbol.hasInstance]; console.log(row(B));
Object.defineProperty(A, Symbol.hasInstance, { value: () => true, configurable: true }); console.log(row(B), "|", row(A));
delete A[Symbol.hasInstance]; console.log(row(A), is(1, 1), is({}, {}), is(1, () => 1), is({}, () => 1));
let n = 0; for (let i = 0; i < 3000; i++) { const C = class { constructor() { this.a = [i, i + 1, "x" + i] } }; const D = class extends C {}; const o = i % 2 ? new C() : new D(); n += is(o, C) + 2 * is(o, D) + 4 * is(l[i % 10], C) }
console.log(n);
