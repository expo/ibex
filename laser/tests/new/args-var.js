// `arguments` in a variable, with and without anything else in it.
function Pair(a, b) { this.car = a; this.cdr = b; }
function list() { var res = null; var a = arguments; for (var i = a.length - 1; i >= 0; i--) res = new Pair(a[i], res); return res; }
function show(l) { let s = ""; for (; l; l = l.cdr) s += l.car + ","; return s; }
function first(x) { var a = arguments; let t = 0; for (let i = 0; i < a.length; i++) { if (i === 1) continue; t += a[i]; } return t + x; }
function other(x) { var a = arguments; for (let i = 0; i < 2; i++) { if (x > 2) a = [7, 8, 9]; } return a.length + ":" + a[0]; }
function out() { var a = arguments; for (let i = 0; i < 1; i++) a; return a; }
function put() { var a = arguments; for (let i = 0; i < a.length; i++) a[i] = a[i] + 1; return a[0] + a[1]; }
function apply() { var a = arguments; for (let i = 0; i < 1; i++) if (a.length > 5) return 0; return Math.max.apply(null, a); }
function nested() { var a = arguments, n = 0; for (let i = 0; i < a.length; i++) for (let j = 0; j < a.length; j++) n += a[i] * a[j]; return n; }
function far() { var a = arguments; let s = ""; for (let i = -1; i < a.length + 2; i++) s += a[i] + ";"; return s; }
function text(k) { var a = arguments; let s = ""; for (let i = 0; i < 2; i++) s += a[k]; return s; }
let t = 0;
for (let k = 0; k < 3000; k++) { t += show(list(k, "a", k + 1)).length; t += first(1, 2, 3, k); t += nested(1, 2, k); t += put(k, 1); t += apply(1, k, 3); }
console.log(t, show(list()), show(list(1)), show(list(1, "x", null, undefined, 2.5)));
console.log(first(4), first(1, 2, 3), other(1, 2), other(5, 6), out(1, 2, 3).length, typeof out(), put(1, 2), apply(3, 9, 2), nested(2, 3), far(1, 2), far());
console.log(text(0), text(1, 5), text("length", 3), text("none"), list.apply(null, [1, 2, 3]).cdr.cdr.car, list(...[4, 5]).cdr.car);
