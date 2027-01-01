// Properties that only some objects have, instanceof with built-in errors, and new on a plain function.
class A { constructor(k) { this.a = 1; if (k) this.b = 2 } } console.log(Object.keys(new A(1)).join(), Object.keys(new A(0)).join()); console.log(new TypeError("x") instanceof TypeError, new TypeError("x") instanceof Error);
function Old(x) { this.x = x } console.log(new Old(3).x);
