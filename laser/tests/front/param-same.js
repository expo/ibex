function f(x, g = () => x) { var x = 2; return g() }
console.log(f(1));
