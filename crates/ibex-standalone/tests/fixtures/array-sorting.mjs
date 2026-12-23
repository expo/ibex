// `toSorted` and numeric comparators have their own loops. Compare them with a generic receiver.
import assert from "node:assert/strict";
const cmps = {none: undefined, sub: (a, b) => a - b, rev: (a, b) => b - a, prop: (a, b) => a.k - b.k, rel: (a, b) => a < b ? -1 : a > b ? 1 : 0, mod: (a, b) => (a % 10) - (b % 10), bool: (a, b) => a > b, nan: () => NaN, zero: () => 0,
  churn: (a, b) => { Array.from({length: 20}, () => ({})); return (a.k ?? a) - (b.k ?? b); }, str: (a, b) => String(a).localeCompare(String(b))};
const make = {
  ints: n => Array.from({length: n}, (_, i) => (i * 7919) % 1009), doubles: n => Array.from({length: n}, (_, i) => ((i * 7919) % 1009) + 0.5), objects: n => Array.from({length: n}, (_, i) => ({k: (i * 31) % 17, i})),
  strings: n => Array.from({length: n}, (_, i) => "k" + (i * 7919) % 1009), wide: n => Array.from({length: n}, (_, i) => "é" + (i * 7) % 13), mixed: n => Array.from({length: n}, (_, i) => [i, "s" + i, undefined, null, NaN][i % 5]),
  holes: n => { const a = new Array(n); for (let i = 0; i < n; i += 2) a[i] = n - i; return a; }, holeDoubles: n => { const a = make.doubles(n); if (n > 2) delete a[1]; return a; },
  sorted: n => Array.from({length: n}, (_, i) => i), filled: n => { const a = new Array(n); for (let i = 0; i < n; i++) a[i] = n - i; return a; },
};
const id = a => { const out = []; for (let i = 0; i < a.length; i++) out.push(i in a, a[i]); return out; };
const run = f => { try { return f(); } catch (e) { return e.name; } };
for (const [kind, m] of Object.entries(make)) for (const n of [0, 1, 2, 3, 63, 65, 500, 1023, 1025, 4096, 4100]) for (const [c, cmp] of Object.entries(cmps)) {
  if (n > 1000 && (c === "churn" || c === "str")) continue;
  const a = m(n), before = id(a), label = `${kind} ${n} ${c}`;
  const got = run(() => { const r = a.toSorted(cmp); assert.equal(Object.getPrototypeOf(r), Array.prototype); assert.notEqual(r, a); return id(r); });
  assert.deepEqual(id(a), before, label + " source");
  // A generic receiver never takes the interpreter's loop.
  assert.deepEqual(got, run(() => id(Array.prototype.toSorted.call({...a, length: n}, cmp))), label);
}
const a = make.ints(200);
assert.throws(() => a.toSorted(() => { throw new RangeError("x"); }), RangeError); assert.throws(() => a.toSorted(1), TypeError); assert.throws(() => a.toSorted(null), TypeError);
{ const src = make.ints(100), r = src.toSorted((x, y) => { src.length = 0; return x - y; }); assert.equal(r.length, 100); assert.deepEqual(r, make.ints(100).sort((x, y) => x - y)); }
class Sub extends Array {} assert.equal(Object.getPrototypeOf(Sub.from([3, 1, 2]).toSorted()), Array.prototype);
assert.deepEqual(Object.freeze([3, 1, 2]).toSorted((x, y) => x - y), [1, 2, 3]);
{ const r = make.objects(300).toSorted((x, y) => x.k - y.k); r.push({k: 1}); r[0] = 5; globalThis.gc?.(); assert.equal(r.length, 301); }
// Default order: shared prefixes, prefixes of each other, NULs, and one-byte characters above ASCII.
{ const parts = ["", "a", "a\0", "a\0b", "abcdefg", "abcdefgh", "abcdefgh\0", "abcdefghi", "abcdefgz", "\xff", "\x80", "é", "Z", "z", "item 10", "item 9", "item 100000", "\u0100", "\ud83d\ude00"];
  const order = (x, y) => { for (let i = 0; i < x.length && i < y.length; i++) if (x.charCodeAt(i) !== y.charCodeAt(i)) return x.charCodeAt(i) - y.charCodeAt(i); return x.length - y.length; };
  for (const kinds of [17, 19]) for (const n of [2, 19, 300, 1023, 1024, 2000]) {
    const src = Array.from({length: n}, (_, i) => parts[(i * 7) % kinds] + (i % 3 ? "" : parts[(i * 5) % kinds])), want = src.slice().sort((x, y) => order(x, y));
    assert.deepEqual(src.toSorted(), want); assert.deepEqual(src.slice().sort(), want); assert.deepEqual(src.map(x => x.slice(0, 5)).sort(), src.map(x => x.slice(0, 5)).sort((x, y) => order(x, y)));
  } }
// One property under several shapes, on the prototype, behind a getter, and under a comparator met cold.
{ const by = [(x, y) => x.k - y.k, (x, y) => y.k - x.k, ({k: x}, {k: y}) => y - x];
  const forms = [i => ({k: i % 7, i}), i => i % 2 ? {k: i % 7, i} : {i, k: i % 7}, i => Object.create({k: i % 7}, {i: {value: i}}), i => ({get k() { return i % 7; }, i}), i => ({k: i % 5 ? i % 7 : NaN, i}), i => ({k: String(i % 7), i})];
  for (const form of forms) for (const cmp of by) for (const n of [2, 40, 900]) {
    const src = Array.from({length: n}, (_, i) => form(i)), want = Array.prototype.toSorted.call({...src, length: n}, cmp).map(o => o.i);
    assert.deepEqual(src.toSorted(cmp).map(o => o.i), want); assert.deepEqual(src.sort(cmp).map(o => o.i), want);
  } }
assert.deepEqual(a.map(() => 0).toSorted.call([2, 1]), [1, 2]);
{ // A comparator that sorts holds no buffer of the sort around it.
  let depth = 0; const nest = () => { if (++depth < 500) [1, 2].sort(nest); return 0; }; nest(); assert.equal(depth, 500);
}
console.log("ok");
