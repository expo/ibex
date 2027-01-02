// create_or_throw() in object.c: a defineProperty trap that refuses is asked a second time.
let n = 0; function C() { return new Proxy({}, { defineProperty(t, k) { n++; return false; } }); }
try { Array.of.call(C, 1); } catch (e) { console.log(e.name); }
console.log(n);
