// Elements by their place as text, and gaps in arrays of whole numbers.
function get(o, n) { return o[n]; }
function set(o, n, x) { o[n] = x; return o; }
var t = 0; for (var i = 0; i < 60; i++) { t += get([1, 2, i], i % 3) + get([5, 6], i & 1 ? "0" : "1"); set([0, 0], "1", i); }
console.log(t, get([1, 2], "1"), get([1, 2], "01"), get([1, 2], "2"), get([1, 2], "-1"), get(new Int8Array([7, 8]), "1"), get("abc", "1"), get({ 1: "x" }, "1"));
console.log(JSON.stringify(set([1, 2], "1", 9)), JSON.stringify(set([1, 2], "3", 9)), set([1, 2], "x", 9).x, set([1], "4", 1).length, JSON.stringify(set({}, "4", 1)));
function rev(a, b) { for (var i = a.length - 1; i >= 0; --i) b[i] = a[i]; return b; }
for (var i = 0; i < 50; i++) rev([1, 2, 3, i], []);
var g = rev([4, 5, 6], []); g[6] = 7;
console.log(g.indexOf(undefined), g.includes(undefined), g.findIndex(function (x) { return x === undefined; }), g.map(function (x) { return x + 1; }).length, g.filter(function () { return true; }).length, g.some(function (x) { return x === undefined; }), g.every(function (x) { return x > 0; }), g.lastIndexOf(undefined));
var n = 0; g.forEach(function () { n++; }); console.log(n, g.reduce(function (a, b) { return a + b; }), g.slice().sort().length, 4 in g.concat([1]));
// Methods that several classes have, called through one name.
function A(v) { this.v = v; } function B(v) { this.v = v; this.w = 1; } function C(v) { this.w = v; this.v = 2; }
A.prototype.run = function (x) { return this.v + x; }; B.prototype.run = function (x) { return this.v * x + this.w; }; C.prototype.run = function (x) { return this.w - x; };
var l = [new A(1), new B(2), new C(3), new A(4)], s = 0;
function go(o, x) { return o.run(x); }
for (var i = 0; i < 4000; i++) s += go(l[i & 3], i);
console.log(s);
l[0].run = B.prototype.run; console.log(go(l[0], 5));
l[1].run = function (x) { return "own" + this.v + x; }; console.log(go(l[1], 5), go(l[2], 1));
l[2].v = "text"; l[3].v = null; console.log(go(l[3], 2), go(l[2], 2), go(new A("q"), 1));
A.prototype.run = C.prototype.run; console.log(go(new A(1), 5), go(l[3], 5));
Object.setPrototypeOf(l[3], B.prototype); console.log(go(l[3], 3)); s = 0; for (var i = 0; i < 4000; i++) s += Number(go(new B(i), 2)); console.log(s);
