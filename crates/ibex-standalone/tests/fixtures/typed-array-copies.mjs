import assert from "node:assert/strict";
const viaProtocol = x => { const out = []; for (let it = x[Symbol.iterator](), s; !(s = it.next()).done;) out.push(s.value); return out; };
const kinds = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array];
for (const K of kinds) for (const n of [0, 1, 5, 300]) {
  const big = K.name.startsWith("Big"), a = new K(n);
  for (let i = 0; i < n; i++) a[i] = big ? BigInt(i) * 99999999999n : [i, -i, i * 1e8, i / 3, NaN, -0, Infinity][i % 7];
  const want = viaProtocol(a);
  for (const got of [[...a], Array.from(a), [1, ...a].slice(1), [1.5, ...a, 2].slice(1, -1), [...a.subarray(0)], [..."", ...a], Array.of(...a)]) assert.deepEqual(got, want, K.name + n);
  assert.deepEqual([...a.subarray(1, 4)], want.slice(1, 4));
  const copy = [...a]; copy.push("x"); copy[0] = {}; assert.equal(copy.length, Math.max(n + 1, 1));
}
const nodeBuffer = Buffer.from("héllo"); assert.deepEqual([...nodeBuffer], viaProtocol(nodeBuffer)); assert.deepEqual(Array.from(nodeBuffer), viaProtocol(nodeBuffer));
class Twice extends Uint8Array { *[Symbol.iterator]() { yield 1; yield 2; } } assert.deepEqual([...new Twice(5)], [1, 2]);
class Plain extends Uint8Array {} assert.deepEqual([...new Plain([3, 4])], [3, 4]);
const own = new Uint8Array(2); own[Symbol.iterator] = () => [9][Symbol.iterator](); assert.deepEqual([...own], [9]); assert.deepEqual(Array.from(own), [9]);
const named = new Uint8Array([1]); named.tag = 1; assert.deepEqual([...named], [1]);
const moved = Object.setPrototypeOf(new Uint8Array(3), {__proto__: Uint8Array.prototype, [Symbol.iterator]: () => ["m"].values()}); assert.deepEqual([...moved], ["m"]);
const none = Object.setPrototypeOf(new Uint8Array([7, 8]), null); assert.throws(() => [...none], TypeError); assert.deepEqual(Array.from(none), Array.from({length: undefined}));
const gone = new Uint8Array(4); structuredClone(gone.buffer, {transfer: [gone.buffer]}); assert.throws(() => [...gone], TypeError); assert.throws(() => Array.from(gone), TypeError);
const grow = new ArrayBuffer(4, {maxByteLength: 16}), auto = new Uint8Array(grow), fixed = new Uint8Array(grow, 0, 4); grow.resize(8); assert.equal([...auto].length, 8); assert.equal([...fixed].length, 4);
grow.resize(2); assert.equal([...auto].length, 2); assert.throws(() => [...fixed], TypeError);
const shared = new Uint8Array(new SharedArrayBuffer(3)); shared[1] = 5; assert.deepEqual([...shared], [0, 5, 0]);
const large = new Uint8Array((1 << 20) + 3); large[1 << 20] = 7; const all = [...large]; assert.equal(all.length, large.length); assert.equal(all[1 << 20], 7);
class A2 extends Array {} assert(A2.from(new Uint8Array(3)) instanceof A2); assert.deepEqual(Array.from(new Uint8Array(3), (x, i) => i), [0, 1, 2]);
assert.deepEqual([].concat(new Uint8Array(2)).length, 1);
for (const K of kinds.slice(0, 9)) for (const src of [[], [1, 2, 3], [1.5, -1, 300, NaN, -0, Infinity, 2 ** 40], [1, , 3], [1, "2", null, undefined, true, {valueOf: () => 9}], new Array(4)]) {
  const want = new K(src.length); for (let i = 0; i < src.length; i++) want[i] = Number(src[i]);
  assert.deepEqual(new K(src), want); assert.deepEqual(new K({...src, length: src.length}), want);
}
assert.throws(() => new BigInt64Array([1]), TypeError); assert.deepEqual([...new BigInt64Array([1n])], [1n]);
{ const a = [1, 2]; a[Symbol.iterator] = () => [7].values(); assert.deepEqual([...new Uint8Array(a)], [7]); }
class Doubled extends Array { *[Symbol.iterator]() { for (let i = 0; i < this.length; i++) yield this[i] * 2; } } assert.deepEqual([...new Uint8Array(Doubled.of(1, 2))], [2, 4]);
console.log("ok");
