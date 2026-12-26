// Each method against a plain loop over the same elements.
import assert from "node:assert/strict";
const kinds = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array];
if (typeof Float16Array === "function") kinds.push(Float16Array);
const isBig = K => K.name.startsWith("Big"), zero = K => isBig(K) ? 0n : 0;
const odd = [3, -1, 300, 0, -0, 1.5, 70000, NaN, Infinity, -Infinity, 2 ** 31, -(2 ** 33) - 5, 7, 3];
const read = a => { const out = []; for (let i = 0; i < a.length; i++) out.push(a[i]); return out; };
const same = (got, want, why) => { assert.equal(got.length, want.length, why); for (let i = 0; i < want.length; i++) assert(Object.is(got[i], want[i]), `${why} [${i}]: ${String(got[i])} for ${String(want[i])}`); };
const fill = (a, step = 1) => { for (let i = 0; i < a.length; i++) a[i] = isBig(a.constructor) ? BigInt((i * 7919 * step) % 1009) - 300n : i % 5 ? (i * 7919 * step) % 1009 - 300 : odd[(i / 5) % odd.length]; return a; };
const views = (K, n) => {
  const size = K.BYTES_PER_ELEMENT, grow = new ArrayBuffer((n + 1) * size, { maxByteLength: (n + 9) * size });
  return [new K(n), new K(new ArrayBuffer((n + 3) * size), 2 * size, n), new K(grow, size), new K(grow, 0, n), new K(new SharedArrayBuffer(n * size))].map(a => fill(a));
};
const ascending = (a, b) => {
  if (typeof a === "bigint") return a < b ? -1 : a > b ? 1 : 0;
  if (a !== a || b !== b) return a !== a ? (b !== b ? 0 : 1) : -1;
  return a - b || (Object.is(a, -0) ? (Object.is(b, -0) ? 0 : -1) : Object.is(b, -0) ? 1 : 0);
};
for (const K of kinds) for (const n of [0, 1, 2, 3, 63, 64, 65, 130, 300]) for (const [v, a] of views(K, n).entries()) {
  const at = `${K.name} ${n} ${v}`, want = read(a), one = isBig(K) ? 1n : 1;
  const stored = list => { const out = new K(list.length); for (let i = 0; i < list.length; i++) out[i] = list[i]; return read(out); };
  let seen = []; for (const x of a) seen.push(x); same(seen, want, at);
  seen = []; a.forEach((x, i, self) => { assert.equal(self, a); assert.equal(i, seen.length); seen.push(x); }); same(seen, want, at);
  same(a.map(x => x + one), stored(want.map(x => x + one)), at);
  same(a.filter((x, i) => i % 3), want.filter((x, i) => i % 3), at);
  same([...a.toReversed()], want.slice().reverse(), at); same([...a.toSorted()], want.slice().sort(ascending), at);
  assert.equal(a.join("; "), want.map(String).join("; ")); assert.equal(String(a), want.map(String).join(",")); same(a, want, at);
  for (const x of [...want.slice(0, 20), want[n - 1], one, 0.5, NaN, undefined, "1", 1e300]) for (const from of [undefined, 0, 1, -1, 64, -64, n, 1e9]) {
    const args = from === undefined ? [x] : [x, from];
    assert.equal(a.indexOf(...args), want.indexOf(...args), at); assert.equal(a.lastIndexOf(...args), want.lastIndexOf(...args), at); assert.equal(a.includes(...args), want.includes(...args), at);
  }
  for (const L of kinds) if (isBig(L) === isBig(K)) {
    const b = new L(n + 3), c = new L(n + 3); b.set(a, 2); for (let i = 0; i < n; i++) c[i + 2] = want[i]; same(b, read(c), at + L.name);
    same(new L(a), read(c).slice(2, 2 + n), at + L.name);
  }
  const f = new K(a); f.fill(want[3] ?? one, 1, -1); same(f, want.map((x, i) => i > 0 && i < n - 1 ? want[3] ?? one : x), at);
  const compare = isBig(K) ? (x, y) => Number(x - y) : (x, y) => x - y, listed = isBig(K) ? want : want.map(x => x !== x ? 0 : x), sortable = () => { const s = new K(a); if (!isBig(K)) for (let i = 0; i < n; i++) if (s[i] !== s[i]) s[i] = 0; return s; };
  same(sortable().sort(compare), listed.slice().sort(compare), at); same(sortable().toSorted((x, y) => compare(y, x)), listed.slice().sort((x, y) => compare(y, x)), at);
  if (!isBig(K)) same(sortable().sort((x, y) => y - x), listed.slice().sort((x, y) => y - x), at);
  a.reverse(); same(a, want.reverse(), at); a.sort(); same(a, want.sort(ascending), at);
}
// The pairs a comparison function sees, as in Node.
for (const [list, pairs] of [[[5, 1], "5,1"], [[1, 3, 5], "3,5 1,3"], [[1, 3, 5, 4, 2], "1,3 4,2 5,2 5,4 1,2 3,2 3,4"]]) for (const method of ["sort", "toSorted"]) {
  const seen = []; new Int8Array(list)[method]((a, b) => { seen.push(`${a},${b}`); return a - b; }); assert.equal(seen.join(" "), pairs, method);
}
// Overlapping views of one buffer convert from a snapshot.
{ const w = new Uint16Array([1, 2, 3, 4]), b = new Uint8Array(w.buffer, 0, 4); w.set(b); same(w, [1, 0, 2, 0], "overlap"); }
// A callback may shrink, detach or change what it walks over.
{ const g = new ArrayBuffer(8, { maxByteLength: 8 }), a = new Uint8Array(g).fill(4), seen = []; a.forEach((x, i) => { if (i === 2) g.resize(4); seen.push(x); }); same(seen, [4, 4, 4, 4, undefined, undefined, undefined, undefined], "shrunk"); }
{ const a = new Float64Array([1, 2, 3, 4]), out = a.filter((x, i) => { if (i === 1) structuredClone(a.buffer, { transfer: [a.buffer] }); return true; }); same(out, [1, 2, NaN, NaN], "detached"); }
{ const a = new Int32Array([3, 1, 2]); a.sort((x, y) => { if (a.byteLength) structuredClone(a.buffer, { transfer: [a.buffer] }); return x - y; }); assert.equal(a.length, 0); }
{ const a = new Uint8Array(6).fill(1); let n = 0; for (const x of a) { a[5] = 9; n += x; } assert.equal(n, 14); }
{ const a = new Uint8Array(4); assert.throws(() => { for (const _ of a) structuredClone(a.buffer, { transfer: [a.buffer] }); }, TypeError); }
{ const a = new Uint8Array(3), it = a.values(); it.next(); it.next(); it.next(); assert.equal(it.next().done, true); assert.equal(it.next().done, true); }
{ const it = new Uint8Array([1, 2, 3])[Symbol.iterator](); let n = 0; for (const x of it) { n += x; if (x === 2) break; } assert.equal(it.next().value, 3); assert.equal(n, 3); }
assert.throws(() => new Uint8Array(3).sort((a, b) => { throw new RangeError("no"); }), RangeError);
same(new Float64Array([2, -0, 0, 1]).sort((a, b) => a - b), [-0, 0, 1, 2], "zeros"); same(new Float64Array([0, -0, 1]).sort((a, b) => b - a), [1, 0, -0], "zeros");
same(new Float64Array([3, NaN, 1]).sort((a, b) => b - a), [3, NaN, 1], "NaN"); same(new Float64Array([Infinity, 1, -Infinity, Infinity]).sort((a, b) => a - b), [-Infinity, 1, Infinity, Infinity], "infinite");
console.log("ok");
