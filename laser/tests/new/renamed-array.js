var V = Array;
V.prototype.foo = function () { return this.length; };
function make(n, x) { var a = new V(n); if (x !== undefined) fill(a, x); return a; }
function fill(a, x) { for (var i = 0; i < a.length; i++) a[i] = x; }
var t = 0; for (var i = 0; i < 300; i++) { var a = make(i % 9 + 1, i & 1 ? false : 7); a[0] = true; t += a.length + (a[0] ? 1 : 0); }
console.log(t, a instanceof V, a instanceof Array);
