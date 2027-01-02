function f() { try { throw 1 } catch (e) { var e = 2 } return e }
console.log(f());
