"use strict";
// Static methods whose names are numbers or symbols, of classes that compiled code knows.
class A { static 7() { return "z"; } static m() { return 1; } static 0() { return "y"; } }
console.log(Object.getOwnPropertyNames(A).join(), Reflect.ownKeys(A).length, Object.keys(A).length, Object.hasOwn(A, 0), A[7](), A.m());
const s = Symbol("s"); class B { static [s]() { return 1; } static x = 5; }
console.log(Object.getOwnPropertySymbols(B).length, Reflect.ownKeys(B).map(String).join(), Object.keys(B).join(), B[s](), B.x);
class C { static 3() { return 1; } static get 1() { return 2; } static "b c"() { return 3; } } console.log(Object.getOwnPropertyNames(C).join(), C[1] + C[3]());
class D extends A { static 2() { return super[0](); } } console.log(Object.getOwnPropertyNames(D).join(), D[2](), D[7]());
