// Reading a variable before its declaration was reached.
function f() { return v } try { console.log(f()) } catch (e) { console.log(e.name) } let v = 3; console.log(f());
