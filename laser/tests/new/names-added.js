// Names that a program puts on built-in objects.
var V = Array;
V.prototype.show = function (w) { var s = "#("; for (var i = 0; i < this.length; i++) s += (i ? " " : "") + show(this[i], w); return s + ")"; };
String.prototype.show = function (w) { return w ? '"' + this + '"' : String(this); };
Number.prototype.show = function () { return "n" + this; };
Function.prototype.show = function () { return "<fn " + this.name + ">"; };
Array.prototype.last = function () { return this[this.length - 1]; };
Array.of3 = function (a, b, c) { return [a, b, c]; };
Date.prototype.plain = 5;
function Pair(a, b) { this.car = a; this.cdr = b; }
Pair.prototype.show = function (w) { return "(" + show(this.car, w) + " . " + show(this.cdr, w) + ")"; };
function show(x, w) { return x === undefined ? "?" : x === null ? "null" : typeof x === "boolean" ? "" + x : x.show(w); }
function named(o, n) { return o[n]; }
var l = [1, "two", new Pair("a", [2, 3]), [], [[4]], null, true, function f1() {}, undefined], t = 0;
for (var r = 0; r < 40; r++) { for (var i = 0; i < l.length; i++) { t += show(l[i], r & 1).length; } t += [1, 2, r].last(); }
console.log(t, l.show(true), l.show(false), [3, 4].last(), Array.of3(1, 2, 3).last(), new Date(0).plain);
console.log("show" in [], "show" in {}, ({}).show, "last" in l, [].show === V.prototype.show, "abc".show(1), (5).show(), named([1], "last") === [].last, named({ last: 1 }, "last"), named({}, "last"));
for (var k in [7, 8]) console.log("key", k);
for (var k2 in new Pair(1, 2)) console.log("key", k2);
for (var k3 in { a: 1 }) console.log("key", k3);
for (var k4 in "ab") console.log("key", k4);
var ODD = 1;
// What the training run never did.
if (ODD) {
  String.prototype.other = function () { return "o" + this; }; Array.prototype.other = 7;
  console.log("x".other(), [].other, show([1, "b"], 1));
  Array.prototype.last = function () { return "changed"; }; console.log([1, 2].last(), l.last());
  delete Array.prototype.show; console.log([].show, "show" in []);
  Object.prototype.show = function () { return "object"; }; console.log(show([1], 1), show(new Pair(1, {}), 1), show({}, 0));
  Array.prototype.push = function () { return "pushed"; }; console.log([].push(3), l.push(4), l.length);
}
