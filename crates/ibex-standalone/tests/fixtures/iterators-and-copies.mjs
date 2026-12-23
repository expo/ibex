// Iterator helpers, Set and Map copies, Set methods and `repeat` each have a direct path.
import assert from "node:assert/strict";
const id = x => x, forms = {array: () => [1, 2, 3, 4, 5].values(), entries: () => ["a", "b"].entries(), set: () => new Set([1, 2]).values(), map: () => new Map([[1, 2], [3, 4]]).entries(), string: () => "a😀b"[Symbol.iterator](),
  matches: () => "a1b22".matchAll(/\d+/g), empties: () => "ab".matchAll(/x*/g), generator: () => (function* () { try { yield 1; yield 2; yield 3; } finally { log.push("closed"); } })(),
  typed: () => new Uint8Array([7, 8]).values()};
let log = [];
const calls = {toArray: it => it.toArray(), map: it => it.map((x, i) => [x, i]).toArray(), filter: it => it.filter((x, i) => i % 2 === 0).toArray(), take: it => it.take(2).toArray(), take0: it => it.take(0).toArray(), drop: it => it.drop(1).toArray(), dropAll: it => it.drop(99).toArray(),
  flatMap: it => it.flatMap((x, i) => [i, i]).toArray(), nested: it => it.flatMap(x => [x].values().map(id)).toArray(), chain: it => it.map(id).filter(() => true).drop(1).take(1).map(x => [x]).toArray(), reduce: it => it.map(id).reduce((a, b) => [a, b]), some: it => it.map(id).some(() => true), every: it => it.map(id).every(() => false), find: it => it.filter(id).find(() => true),
  forEach: it => { const seen = []; it.map(id).forEach((x, i) => seen.push(x, i)); return seen; }, spread: it => [...it.map(id)], from: it => Array.from(it.map(id)), mapThrow: it => it.map(() => { throw new RangeError("m"); }).toArray(), set: it => [...new Set(it.map(id))],
  manual: it => { const h = it.map(id).take(2); return [h.next(), h.return(), h.next(), h.return()]; }, finish: it => { const h = it.map(id); h.toArray(); return [h.next(), h.next()]; }, partial: it => { const h = it.map(id).drop(1); h.next(); return [h.return(), h.next()]; }};
const outcome = (call, it) => { log = []; try { return [call(it), log]; } catch (e) { return [e.name, log]; } };
// A script's own `next` always goes through calls and result objects.
const scripted = it => Object.setPrototypeOf({next: () => it.next(), return: () => { it.return?.(); return {}; }}, Iterator.prototype);
for (const [f, make] of Object.entries(forms)) for (const [c, call] of Object.entries(calls)) assert.deepEqual(outcome(call, make()), outcome(call, scripted(make())), f + " " + c);
{ const h = [1, 2].values().map(() => h.next()); assert.throws(() => h.next(), TypeError); }
{ const h = Object.freeze([1, 2, 3].values().map(id)); assert.equal(h.next().value + h.next().value, 3); const g = [1, 2].values().map(id); for (let i = 0; i < 40; i++) g["k" + i] = i; delete g.k3; assert.equal(g.next().value + g.next().value, 3); assert(g.next().done); }
for (const receiver of [{}, 1, [1].values()]) assert.throws(() => Object.getPrototypeOf([1].values().map(id)).next.call(receiver), TypeError);
// A long chain throws instead of exhausting the native stack.
for (const n of [500, 100000]) for (const op of ["next", "return"]) {
  let it = [1, 2].values(); for (let i = 0; i < n; i++) it = it.map(x => x + 1);
  if (n > 1000) assert.throws(() => it[op](), RangeError); else it[op]();
}
{ let depth = 0; const f = () => [0].values().flatMap(() => { depth++; return f(); }); assert.throws(() => f().next(), RangeError); assert(depth > 100); }
assert.deepEqual([1].values().map(id).toArray(), [1]);
for (const [n, d] of [[0, 0], [3, 0], [8, 0], [9, 5], [1000, 0], [1000, 900], [1500, 3]]) for (const key of [i => i, i => "k" + i, i => i % 2 ? {i} : i, i => i ? i + 0.5 : -0, i => i ? BigInt(i) : NaN]) {
  const src = new Set(), m = new Map(); for (let i = 0; i < n; i++) { const k = key(i); src.add(k); m.set(k, {i}); } let i = 0; for (const k of src) if (i++ < d) { src.delete(k); m.delete(k); }
  const copy = new Set(src), mc = new Map(m), u = src.union(new Set(["zz"])); const ks = [...src];
  assert.equal(copy.size, src.size); assert(ks.every(k => copy.has(k) && u.has(k) && mc.get(k) === m.get(k))); assert.deepEqual([...copy], ks); assert.deepEqual([...mc.keys()], ks);
  copy.add("new"); mc.set("new", 1); copy.delete(ks[0]); assert(!src.has("new") && !m.has("new") && (n === d || src.has(ks[0]))); assert.equal(copy.has("new"), true); copy.clear(); assert.equal(src.size, n - d);
  Array.from({length: 3000}, () => ({})); assert(ks.every(k => u.has(k))); for (let j = 0; j < 50; j++) u.add({j}); assert.equal(u.size, src.size + 51);
  assert.equal(src.difference(new Set(ks.slice(1))).size, Math.min(1, ks.length)); assert.equal(src.intersection(new Set(ks)).size, src.size); assert.equal(src.symmetricDifference(new Set(ks)).size, 0); assert(src.isSubsetOf(new Set(ks)) && src.isSupersetOf(new Set(ks)));
}
{ // Only the same kind copies whole.
  const pairs = new Set([["a", 1], ["b", 2]]), m = new Map(pairs); assert(m.set("c", 3) === m && m.get("a") === 1 && m.size === 3 && pairs.size === 2);
  const s = new Set(m); assert(s.add(1) === s && s.size === 4 && [...s][0][0] === "a"); assert.throws(() => new Map(new Set([1])), TypeError);
}
class S2 extends Set {} assert(new S2(new Set([1])) instanceof S2);
for (const s of ["", "a", "abc", "é", "✓", "x\u0100", "\ud83d\ude00"]) for (const n of [0, 1, 2, 100, 5000, 2.9]) { const r = s.repeat(n); let w = ""; for (let i = 0; i < Math.trunc(n); i++) w += s; assert.equal(r, w); }
for (const n of [-1, Infinity]) assert.throws(() => "a".repeat(n), RangeError); assert.throws(() => "ab".repeat(2 ** 30), RangeError); assert.equal("".repeat(2 ** 28), ""); assert.equal(String.prototype.repeat.call(12, 2), "1212");
{ const order = []; String.prototype.repeat.call({toString() { order.push("s"); return "a"; }}, {valueOf() { order.push("n"); return 2; }}); assert.equal(order.join(), "s,n"); }
console.log("ok");
