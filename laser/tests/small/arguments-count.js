// Functions that only count their arguments or take them by number.
function count() { return arguments.length }
console.log(count(), count(1), count(undefined, undefined), count(1, "b", null, {}, []));
function make(type, config, children) {
  const n = arguments.length - 2; let c;
  if (n === 1) c = children; else if (n > 1) { c = Array(n); for (let i = 0; i < n; i++) c[i] = arguments[i + 2] }
  return JSON.stringify([type, config, c, n]);
}
console.log(make("a"), make("a", null), make("a", { x: 1 }, "k"), make("a", undefined, "k", 2, [3], { y: true }), make("p", 1, undefined));
function sum() { let s = 0; for (var i = 0; i < arguments.length; i++) s += arguments[i]; return s }
let t = 0; for (let i = 0; i < 2000; i++) t += sum(i, 1, 2) + sum() + sum(i);
console.log(t, sum("a", 1, null, undefined), sum(...[1, 2, 3, 4]), sum.apply(null, [5, 6]), sum.call(null, 7, 8, 9), sum.length, make.length);
function out(a, b) { return [arguments[0], arguments[1], arguments[2], arguments[-1], arguments[0.5], arguments[NaN - 1], arguments[1 / 0 - 1]] }
console.log(out(), out(1), out(1, "z", 3, 4));
// Parameters that change do not change the arguments.
function changed(a, b = 5) { a = 9; b++; return [a, b, arguments[0], arguments[1], arguments.length] }
console.log(changed(), changed(1), changed(1, 2, 3));
const more = (...l) => l.length; function pass(f) { return more(arguments[arguments.length - 1], arguments.length) + f(arguments.length) }
console.log(pass(x => x * 10, 1, 2));
class C { constructor(a) { this.n = arguments.length; this.last = arguments[arguments.length - 1] } add(a, b) { return arguments.length < 2 ? a : a + b + arguments.length } }
class D extends C { constructor(...a) { super(...a); this.d = 1 } } class E2 extends C {}
console.log(new C, new C(1, 2), new D(1, 2, 3), new E2(4, 5), new C(0).add(1), new C(0).add(1, 2), new C(0).add("x", undefined, 3));
console.log([3, 4].map(function (x) { return arguments.length + ":" + arguments[1] }), [5, 6].map(count), ["a"].reduce(function () { return arguments.length }, 0));
// Uses that need the object.
function whole() { const a = arguments; return [typeof a, Array.isArray(a), a.length, [...a].join("+"), Object.prototype.toString.call(a)] }
function handed() { return Array.prototype.slice.call(arguments, 1) } function named(k) { return arguments[k] } function inner() { return (() => arguments.length + (arguments[0] || 0))() }
console.log(whole(1, 2), handed(1, 2, 3), named(0), named("length", 2), named("0"), inner(4, 5), inner());
function set() { arguments[0] = 7; return arguments[0] + arguments.length } console.log(set(1, 2), (function () { return typeof arguments[Symbol.iterator] })());
function* gen() { yield arguments.length; yield arguments[1] } console.log([...gen(1, "g")]);
function big() { return arguments[arguments.length - 1] ** 2 + arguments[+"1"] } console.log(big(2, 3), big(1, 2, 3));
let deep = 0; function rec(n) { return arguments[0] <= 0 ? arguments.length : rec(n - 1, n, n) + (deep += arguments.length) } console.log(rec(50), deep);
function late(n) { let s = ""; for (let i = 0; i < arguments.length; i++) { try { if (i === 2) throw new Error("e" + i); s += arguments[i] } catch (e) { s += e.message + arguments[i] } } return s } console.log(late(1, "b", 3, 4), late());
