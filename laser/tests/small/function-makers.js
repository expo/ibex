// Functions that make functions, called at the top of the program, and `apply` with lists.
const log = [];
const poly = (t, e) => (r, n, ...o) => r | 1 && n == null ? undefined : (e.call(n) ?? n[t]).apply(n, o);
function at(i) { return this[i < 0 ? this.length + i : i]; }
const get = poly("at", function () { if (Array.isArray(this) || typeof this == "string") return at; });
const last = poly("findLast", function () { if (Array.isArray(this)) return function (f) { for (let i = this.length - 1; i >= 0; i--) if (f(this[i], i, this)) return this[i]; }; });
const up = poly("toUpperCase", function () {}), cut = poly("slice", () => undefined);
var esm = (fn, res) => () => (fn && (res = fn(fn = 0)), res);
var a1 = esm(() => { log.push("a1"); return [1, 2]; }), a2 = esm(() => { log.push("a2"); a1(); return "two"; });
function counter(step) { let n = 0; return function (k = 1) { n += step * k; return this === undefined ? n : [n, this.name]; }; }
const c1 = counter(1), c2 = counter(10), o = { name: "o", c: counter(100) };
function early() { return typeof later; } log.push(early()); var later = counter(5); log.push(later(), later(2));
const l = []; for (let i = 0; i < 3; i++) l.push(counter(i));
class T { at(i) { return "T" + i; } slice(...x) { return x.length; } }
function sum(a, b = 5, ...r) { return `${this}:${a}:${b}:${r.length}:${r.reduce((x, y) => x + y, 0)}`; }
function count() { return arguments.length; }
for (let k = 0; k < 4; k++) {
  log.push(get(0, [1, 2, 3 + k], -1), get(0, "abc", 1), get(0, "abc", -k), get(0, null, 1), get(0, new T(), 4), get(0, new Uint8Array([7, 8]), -1));
  log.push(last(0, [1, 5, 2, 8, 3], (x) => x > 4), last(0, [1], (x) => x > 4), up(0, "abc"), cut(0, "abcdef", 1, 4), cut(0, [1, 2, 3], 1).length, cut(0, new T(), 1, 2, 3));
  log.push(a2(), a1().length, c1(), c2(2), o.c(), l.map((f) => f(k + 1)).join("/"));
  const args = [k, 2]; if (k > 1) args.push(3, 4); if (k === 3) args[6] = 9;
  log.push(sum.apply("t", args), sum.apply("u", [k]), sum.apply("v", [undefined, undefined]), sum.apply(k, []), sum.call(1, ...args), count.apply(null, args), Math.max.apply(null, args.slice(0, 2)));
  try { sum.apply("x", 5); } catch (e) { log.push(e.constructor.name); }
  log.push(sum.apply("w"), sum.apply("w", null), sum.apply("w", { length: 2, 0: "p", 1: "q" }));
}
console.log(poly.name, poly.length, get.name, get.length, c1.name === counter(1).name, get === last, poly("x", at) === poly("x", at));
console.log(log.join(" "));
