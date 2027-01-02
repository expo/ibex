// a field of a class in an object that is a proxy: the trap is asked twice if it says no
let n = 0; const p = new Proxy({}, { defineProperty() { n++; return false; } });
try { class A extends function () { return p; } { x = 1; } new A(); } catch (e) { console.log(n, e.message); }
