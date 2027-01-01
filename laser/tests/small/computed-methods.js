// The order of methods with computed names.
class C { a() { return "A" } ["b" + 1]() { return "B" } c() { return "C" } }
console.log(Object.getOwnPropertyNames(C.prototype).join(), new C().b1());
const k = { toString() { return "z" } }; class D { a() { return "A" } [k]() { return "Z" } c() { return "C" } static [k] = 5; [1]() {} } console.log(Object.getOwnPropertyNames(D.prototype).join(), new D().z(), D.z);
