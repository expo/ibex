function f() { try { throw 1 } catch (e) { let g = () => e; e = 2; return g() } }
console.log(f());
