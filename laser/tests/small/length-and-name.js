// The length and name of functions, which can be deleted.
function f1(x = 42) {} function f2(x, y = 1) {} const c = [1, 2, 3].map((x) => x * -0); console.log(f1.length, f2.length, c);
console.log(Object.getOwnPropertyDescriptor(f1, "length"), Object.getOwnPropertyDescriptor(f2, "name")); delete f1.length; console.log(f1.length);
