// `arguments` by number and handed on with apply in the same function, and functions with properties of their own.
function memo(func, options = {}) {
  let root = { s: 0, v: undefined, o: null, p: null }, count = 0, last;
  const node = () => ({ s: 0, v: undefined, o: null, p: null });
  function memoized() {
    let at = root;
    const { length } = arguments;
    for (let i = 0, l = length; i < l; i++) {
      const arg = arguments[i];
      if (typeof arg === "function" || typeof arg === "object" && arg !== null) {
        let c = at.o;
        if (c === null) at.o = c = new WeakMap;
        const n = c.get(arg);
        if (n === undefined) { at = node(); c.set(arg, at); } else at = n;
      } else {
        let c = at.p;
        if (c === null) at.p = c = new Map;
        const n = c.get(arg);
        if (n === undefined) { at = node(); c.set(arg, at); } else at = n;
      }
    }
    if (at.s === 1) return at.v;
    let result = func.apply(null, arguments);
    count++;
    if (options.same) {
      if (last !== undefined && options.same(last, result, arguments[0])) result = last;
      last = result;
    }
    at.s = 1; at.v = result;
    return result;
  }
  memoized.clear = () => { root = node(); count = 0; };
  memoized.count = () => count;
  return memoized;
}
const objs = Array.from({ length: 30 }, (_, i) => ({ id: i }));
const sum = memo((a, b, c) => a.id * 100 + (b === undefined ? 7 : b) + (c ? c.length : 0));
const same = memo(function (a, ...l) { return [a.id >> 2, l.length]; }, { same: (x, y, a) => x[0] === y[0] && a.id !== 5 });
let t = 0;
for (let k = 0; k < 60; k++) for (const o of objs) { t = (t * 31 + sum(o) + sum(o, k % 7) + sum(o, k % 5, "abc")) | 0; t = (t * 31 + same(o)[0] + same(o, 1, 2)[1]) | 0; }
console.log(t, sum.count(), same.count());
sum.clear(); console.log(sum(objs[3], 4), sum.count(), sum(objs[3]), sum(objs[3], undefined), sum.count());

function pass() { return target.apply(this, arguments); }
function first() { return arguments.length ? target.apply(this, arguments) + ":" + String(arguments[0]) + String(arguments[arguments.length - 1]) + String(arguments[9]) : "none"; }
function odd() { return arguments[-1] === undefined ? target.apply(this, arguments) + arguments.length : "?"; }
function named() { const k = "length"; return target.apply(this, arguments) + arguments[k]; }
function by(k) { return target.apply(this, arguments) + String(arguments[k]) + arguments.length; }
function target(a, b) { return `${this && this.n}|${a}|${b}|${arguments.length}`; }
const me = { n: "me", pass, first, odd, named, by };
let s = [];
for (let i = 0; i < 200; i++) s = [me.pass(i, 2, 3), me.first(i, "x", i), me.first(), me.first(undefined), me.odd(), me.odd(1, 2), me.named(4, 5, 6), me.by(1, i), me.by("length", 3), me.by(0)];
console.log(s.join("\n"));

// Another function than the built-in one gets the real thing.
const own = { apply(self, args) { return [Object.prototype.toString.call(args), Array.isArray(args), args.length, args[1]].join(); } };
function other() { return own.apply(null, arguments) + arguments.length + arguments[0]; }
let r; for (let i = 0; i < 100; i++) r = other(i, i + 1);
console.log(r);
// What a function is given can be changed by the one it is handed on to, but only for that one.
function change(a) { arguments[0] = "changed"; return a + String(arguments[0]); }
function keeps() { const x = change.apply(null, arguments); return x + arguments[0] + arguments.length; }
for (let i = 0; i < 100; i++) r = keeps(i, 1);
console.log(r);
let deep = 0; function down(n) { deep++; return arguments.length > 1 && arguments[0] > 0 ? down.apply(null, [arguments[0] - 1, arguments[1]]) + arguments[1] : 0; }
function again() { deep++; if (arguments[0] <= 0) return arguments.length; arguments[0]; return next.apply(null, arguments); }
function next(n, x) { return again(n - 1, x, n); }
console.log(down(50, 2), again(40, 1), deep);
try { (function () { null.apply(null, arguments); return arguments.length; })(1); } catch (e) { console.log(e.name); }
// Functions with properties of their own that compiled code runs all the same.
function counter(step) { let n = 0; function go(by) { n += by === undefined ? step : by; return n; } go.reset = () => { n = 0; }; go.step = step; return go; }
const cs = [counter(1), counter(2), counter(3)];
for (let i = 0; i < 3000; i++) cs[i % 3](i % 4 ? undefined : i);
console.log(cs.map((c) => c()).join(), cs[1].step, cs[0].name, cs[0].length); cs[1].reset(); console.log(cs[1](5), Object.keys(cs[1]).join());
