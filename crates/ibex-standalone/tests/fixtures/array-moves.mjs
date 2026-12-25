// The block moves must match one-at-a-time moves on every array they accept or refuse.
import assert from "node:assert/strict";
const slow = {
  unshift(a, items) { return Array.prototype.unshift.apply(new Proxy(a, {}), items); },
  splice(a, args) { return Array.prototype.splice.apply(new Proxy(a, {}), args); },
  reverse(a) { Array.prototype.reverse.call(new Proxy(a, {})); },
};
const sources = [
  () => [], () => [1], () => [1, 2, 3, 4, 5], () => [1.5, 2.5, 3.5], () => ["a", {b: 1}, 2.5, null, undefined, NaN, -0],
  () => [1, , 3], () => [1, , 3, 4, {b: 2}], () => Array.from({length: 1500}, (_, i) => i % 3 ? i : {i}), () => Object.assign([1, 2, 3], {name: "n"}),
  () => { const a = [1, 2, 3, 4]; a.length = 2; return a; }, () => new Array(5), () => { const a = [0.5]; a.pop(); return a; },
];
const items = [[], [7], [0.25, "x"], [{y: 1}, , 3], Array.from({length: 40}, (_, i) => ({i}))];
const same = (a, b) => { assert.deepEqual(a, b); assert.deepEqual(Object.keys(a), Object.keys(b)); assert.equal(a.length, b.length); };
for (const make of sources) {
  { const a = make(), b = make(); assert.equal(a.reverse(), a); slow.reverse(b); same(a, b); a.push(9); b.push(9); same(a, b); }
  for (const extra of items) {
    { const a = make(), b = make(); assert.equal(a.unshift(...extra), slow.unshift(b, extra)); same(a, b); }
    { const a = make(), b = make(), c = a.concat(b, extra, 5, [1.5], [[1]]); let want = [];
      for (const part of [a, b, extra]) { const at = want.length; want.length += part.length; part.forEach((v, i) => { want[at + i] = v; }); }
      want.push(5, 1.5, [1]); same(c, want); same(a, make()); }
    for (const start of [0, 1, 3, -2, 99]) for (const count of [0, 1, 2, 99]) {
      const a = make(), b = make();
      same(a.splice(start, count, ...extra), slow.splice(b, [start, count, ...extra]));
      same(a, b); a.push(1); b.push(1); same(a, b);
    }
  }
}
for (const lock of [Object.freeze, Object.seal, Object.preventExtensions]) {
  for (const change of [a => a.unshift(1), a => a.splice(0, 0, 9), ...(lock === Object.preventExtensions ? [] : [a => a.splice(0, 1)])]) assert.throws(() => change(lock([1, 2, 3])), TypeError);
}
assert.throws(() => Object.freeze([1, 2]).reverse(), TypeError);
{ const a = lockLength([1, 2, 3]); assert.throws(() => a.unshift(0), TypeError); assert.throws(() => a.splice(0, 1), TypeError); }
function lockLength(a) { return Object.defineProperty(a, "length", {writable: false}); }
class List extends Array {}
{ const a = List.from([1, 2, 3]); assert(a.splice(0, 1) instanceof List); assert(a.concat([1]) instanceof List); assert.equal(a.length, 2); }
{ const a = [1, 2, 3, 4]; const cut = a.splice(1, {valueOf() { a.length = 1; return 2; }}); assert.deepEqual([a.length, cut.length], [2, 2]); }
{ const a = [1]; a[Symbol.isConcatSpreadable] = false; assert.equal([0].concat(a)[1], a); }
{ const a = [1, 2]; assert.deepEqual(a.concat(a, a), [1, 2, 1, 2, 1, 2]); a.unshift(a); assert.equal(a[0], a); }
{ // Old arrays holding young values survive collection after each move.
  const old = Array.from({length: 300}, (_, i) => ({i}));
  for (let round = 0; round < 200; round++) {
    old.unshift({i: -1 - round}); old.splice(150, 1, {i: 1000 + round}); old.reverse(); old.reverse(); old.pop();
    for (let i = 0; i < 50; i++) ({junk: [i]});
  }
  assert(old.every(o => typeof o.i === "number")); assert.equal(old.length, 300); assert.equal(old[0].i, -200);
}
console.log("ok");
