import assert from "node:assert/strict";
// Key lists stay right through every change to an object with many properties.
let seed = 7; const rnd = n => (seed = (seed * 1103515245 + 12345) & 0x7fffffff) % n;
for (let round = 0; round < 12; round++) {
  const o = {}, sym = Symbol("s"), index = new Map(), names = new Map();
  const at = k => (/^(0|[1-9]\d*)$/.test(k) ? index : names), shown = () => [...[...index].sort(([a], [b]) => a - b), ...names].filter(([, v]) => v.on);
  const set = (k, v) => { k = String(k); const p = at(k).get(k); if (p) p.v = v; else at(k).set(k, {v, on: true}); o[k] = v; };
  for (let i = 0; i < 90; i++) set(rnd(3) ? "k" + i : i * 7 % 50, i);
  for (let step = 0; step < 60; step++) {
    const all = [...index.keys(), ...names.keys()], k = all[rnd(all.length)], p = at(k).get(k);
    switch (rnd(7)) {
      case 0: delete o[k]; at(k).delete(k); break;
      case 1: set("n" + step, step); break;
      case 2: set(rnd(90), step); break;
      case 3: Object.defineProperty(o, k, {enumerable: false}); p.on = false; break;
      case 4: Object.defineProperty(o, k, {enumerable: true}); p.on = true; break;
      case 5: set(k, "v" + step); break;
      case 6: o[sym] = step;
    }
    const want = shown(), keys = want.map(([k]) => k), seen = []; for (const k in o) seen.push(k);
    assert.deepEqual(Object.keys(o), keys); assert.deepEqual(seen, keys);
    assert.deepEqual(Object.values(o), want.map(([, p]) => p.v)); assert.deepEqual(Object.entries(o), want.map(([k, p]) => [k, p.v]));
  }
}
{ // A getter that edits the object part way through.
  const o = {}; for (let i = 0; i < 70; i++) o["k" + i] = i; Object.defineProperty(o, "g", {enumerable: true, get() { delete o.z; o.y = 1; return 5; }}); o.z = 1;
  assert.deepEqual(Object.entries(o).slice(-1), [["g", 5]]); assert.deepEqual(Object.keys(o).slice(-2), ["g", "y"]); Object.freeze(o); assert.equal(Object.keys(o).length, 72);
}
// Unpaired surrogates survive iteration.
const units = s => Array.from({length: s.length}, (_, i) => s.charCodeAt(i)), odd = "a\ud800b\udc00\ud83d\ude00é✓\ud800", points = [[97], [0xd800], [98], [0xdc00], [0xd83d, 0xde00], [0xe9], [0x2713], [0xd800]];
for (const list of [[...odd], ((...a) => a)(...odd), Array.from(odd)]) assert.deepEqual(list.map(units), points);
assert.deepEqual(Object.keys(Object.groupBy(odd, c => c)).map(units), points.slice(0, -1));
assert.deepEqual(Object.entries(Object.groupBy([1, 2.5, -0, "1", null], x => x)), [["0", [-0]], ["1", [1, "1"]], ["2.5", [2.5]], ["null", [null]]]);
for (const s of ["", "a", "héllo", "日本", "\0\x7f\x80\xff", "x".repeat(3000)]) for (const n of [undefined, 0, 1, 3, -1]) {
  const want = []; for (let i = 0; i < s.length && i < (n === undefined || n < 0 ? Infinity : n); i++) want.push(s[i]);
  const got = s.split("", n); assert.deepEqual(got, want); got.push("z"); assert.equal(got.length, want.length + 1);
}
// Joining writes integers without building strings for them.
const slow = (a, s) => { let r = ""; a.forEach((x, i) => { r += (i ? s : "") + (x ?? ""); }); return r; };
for (const a of [[], [-0, 1, -1], [2147483647, -2147483648, 2147483648, -2147483649], [1.5, NaN, 1e21, 1e-7], [1, "é", 2, "日", -44, null], Array.from({length: 3000}, (_, i) => i * (i & 1 ? -7 : 3))]) for (const s of [",", "", "→"]) assert.equal(a.join(s), slow(a, s));
// BigInt text against digit-at-a-time arithmetic, across word boundaries.
for (const radix of [2, 8, 10, 16, 36]) for (const n of [1, 8, 9, 10, 31, 32, 33, 64, 200]) {
  let text = "", value = 0n; for (let i = 0; i < n; i++) { const d = i ? rnd(radix) : 1 + rnd(radix - 1); text += d.toString(36); value = value * BigInt(radix) + BigInt(d); }
  assert.equal(value.toString(radix), text); assert.equal((-value).toString(radix), "-" + text);
  const prefix = {2: "0b", 8: "0o", 10: "", 16: "0x"}[radix]; if (prefix !== undefined) assert.equal(BigInt(prefix + text), value);
  if (value <= 2n ** 53n) assert.equal(Number(value).toString(radix), text);
}
assert.equal((1n << 320n).toString(16), "1" + "0".repeat(80)); assert.throws(() => BigInt("12x"), SyntaxError); assert.equal(BigInt("000"), 0n);
// Case mapping where one unit is not enough.
for (const [s, low, up] of [["ΑΣ✓", "ας✓", "ΑΣ✓"], ["ΑΣ", "ας", "ΑΣ"], ["ß✓", "ß✓", "SS✓"], ["İ", "i̇", "İ"], ["\u{10400}É✓", "\u{10428}é✓", "\u{10400}É✓"], ["\ud800Ā", "\ud800ā", "\ud800Ā"], ["Ÿÿ", "ÿÿ", "ŸŸ"]]) { assert.equal(s.toLowerCase(), low); assert.equal(s.toUpperCase(), up); }
{ // Backwards search over dense, holey and accessor elements.
  const a = [1, , 3, 1]; assert.equal(a.lastIndexOf(1), 3); assert.equal(a.lastIndexOf(1, -2), 0); assert.equal(a.lastIndexOf(undefined), -1); assert.equal([NaN].lastIndexOf(NaN), -1); assert.equal([0].lastIndexOf(-0), 0);
  const b = [1, 2, 3]; Object.defineProperty(b, 1, {get: () => 9}); assert.equal(b.lastIndexOf(9), 1); assert.equal(b.lastIndexOf(2), -1);
}
for (const T of [Uint8Array, Int8Array, Uint8ClampedArray, Float32Array]) {
  const src = [300, -1, 1.7, NaN, 4294967297, Infinity], want = new T(src.length); src.forEach((x, i) => { want[i] = x; }); assert.deepEqual(new T(src), want);
  const t = new T([1, 2, 3]); assert.deepEqual([...t.map(function (x, i, a) { return x * this.k + a.length; }, {k: 2})], [5, 7, 9]); assert.equal(t.reduce((a, x) => a + x), 6); assert.equal(t.reduceRight((a, x) => a + x, ""), "321");
  assert.deepEqual([...t.filter(x => x > 1)], [2, 3]); assert.equal(t.find(x => x > 1), 2); assert(t.some(x => x === 3) && !t.every(x => x > 1)); assert.throws(() => t.map(class {}), TypeError); assert.throws(() => t.forEach(() => { throw new RangeError("t"); }), RangeError);
}
console.log("ok");
