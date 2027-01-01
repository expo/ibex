// Small functions that are put where they are called: guesses by name that are wrong, calls that come too early, functions that never return
// or never get a value, too few and too many arguments, and globals that are constant or only look so.
const rotr = (w, s) => (w << (32 - s)) | (w >>> s);
function max2(a, b) { return a > b ? a : b; }
class P { constructor(x) { this.x = x; } get2() { return this.x * 2; } half() { return this.x / 2; } }
function early() { try { return later(3); } catch (e) { return e.name; } }
let s = 0; for (let i = 0; i < 1000; i++) { s = (s + rotr(i * 77777, i & 31)) | 0; s = max2(s, i); }
console.log(s, early());
const later = x => x + 1;
console.log(early(), later(1), max2(1), max2(5, 2, 7));
const p = new P(5), q = { get2() { return "q"; }, x: 1 };
let t = ""; for (const o of [p, q, p]) t += o.get2(); console.log(t, p.half());
function bad(o) { return o.a.b; }
try { bad({}); } catch (e) { console.log(e.name); }
let u = max2; console.log(u(3, 4), [3, 1, 2].map(x => max2(x, 2)).join());
{
console.log(typeof f1, (() => { try { return K1; } catch (e) { return e.name; } })());
function f1() { return 1; }
const K1 = 5;
console.log(f1(), K1);
}
const other = { get() { throw 1; }, is(a, b) { return a; }, has(x) { if (x) return x; } };
function maps(n) { const m = new Map([[1, 2], [3, 4]]), s = new Set([5]); return [n, m.size, m.get(1), m.get(3), Object.is(n, 0), m.get(), [...m.keys()], s.has(5), s.has()].join(); }
console.log(maps(3), other.is(4), other.has(0), other.has(2)); try { other.get(); } catch (e) { console.log(e); }
var set1; function init() { set1 = "inside"; } function look() { return set1; } console.log(look()); init(); console.log(look());
(() => { let inner; const read = () => inner; (() => { inner = 7; })(); console.log(read()); function late2() { return read(); } console.log(late2()); })();
const twice = f => f() + f(), one = () => 1; console.log(twice(one), twice(() => "a"));
function rec(n) { return n ? rec(n - 1) : "end"; } console.log(rec(50));
let swap = x => x + 1; const use = x => swap(x); console.log(use(1)); swap = x => x * 10; console.log(use(1));
