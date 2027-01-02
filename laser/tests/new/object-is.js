// Object.is() in compiled code: with every sort of value, under another name, with too few arguments, and replaced.
const is = typeof Object.is === "function" ? Object.is : (x, y) => x === y;
const o = {}, p = { a: 1 }, f = () => 1;
const all = [0, -0, 1, 1.5, NaN, 0 / 0, Infinity, -Infinity, "", "a", "ab", "a" + String("b"), "é", "日本", null, undefined, true, false, o, p, f, 10n, 5n + 5n, 11n, Symbol.iterator, [], 2 ** 53, 4294967296];
let s = "";
for (let k = 0; k < 40; k++) { s = ""; for (const x of all) { for (const y of all) s += is(x, y) ? 1 : 0; s += "\n"; } }
console.log(s);
function same(a, b) { for (let i = 0; i < a.length && i < b.length; i++) if (!is(a[i], b[i])) return false; return true; }
let n = 0;
for (let i = 0; i < 3000; i++) { if (same([i, "x" + i % 7, o], [i, "x" + i % 5, o])) n++; if (Object.is(i % 3 - 1, -0)) n += 1000; if (Object.is(i * 0.5, i / 2)) n++; if (Object.is(-i * 0, 0)) n += 7; }
console.log(n);
console.log(Object.is(), Object.is(undefined), Object.is(1), Object.is(null), Object.is(NaN, NaN, 3), Object.is.length, Object.is.name);
const list = [3, NaN, -0]; console.log(list.map((x) => Object.is(x, NaN)), list.map((x) => is(x, 0)), [1, 2].some(Object.is), [0, 1].every(Object.is));
class A { eq = is; test(x) { return this.eq(x, this) || this.eq(NaN, x); } }
const a = new A; console.log(a.test(a), a.test(NaN), a.test(p));
const old = Object.is;
try { Object.is = () => "mine"; } catch (e) { console.log(e.name); }
console.log(Object.is(1, 2) === "mine" || Object.is(1, 2) === false, is(1, 1), old === is);
