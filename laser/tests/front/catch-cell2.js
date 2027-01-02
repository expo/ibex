function f() { try { throw 1 } catch (e) { let g = () => e; return g() } }
console.log(f());
