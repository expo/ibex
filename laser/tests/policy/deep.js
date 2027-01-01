console.log("start"); let d = 0; function f() { d++; return f() + 1; } try { f(); } catch (e) { console.log(e instanceof RangeError, d > 1000); }
