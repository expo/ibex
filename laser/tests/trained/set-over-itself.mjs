// A set() that copies a typed array over itself, where the analysis allows other kinds of sources as well.
// a.set(a piece of itself, at), all small cases; the training run sees only some of it
const say = a => Array.from(a).join(); let bad = 0, n = 0;
const slow = (l, p, q, at) => { const from = l.slice(p, q); if (at < 0 || at + from.length > l.length) return "RangeError"; const r = l.slice(); for (let i = 0; i < from.length; i++) r[at + i] = from[i]; return r.join(); };
const t = f => { try { return f(); } catch (e) { return e.name; } };
const go = (K, len, p, q, at) => { const a = new K(len); for (let i = 0; i < len; i++) a[i] = i + 1; const l = Array.from(a); const r = t(() => (a.set(a.subarray(p, q), at), 1)); const got = r === 1 ? say(a) : r, want = slow(l, p, q, at); n++; if (got !== want && bad++ < 6) console.log(K.name, len, p, q, at, got, "and not", want); };
for (const K of [Uint8Array, Int16Array, Int32Array, Float64Array]) for (const len of [0, 1, 5, 9, 17]) for (let p = 0; p <= len; p += 1) for (let q = p; q <= len; q += 2) for (let at = 0; at < 5; at++) go(K, len, p, q, at);
const g = (K, x, at) => { const a = new K(6); const r = t(() => (a.set(x, at), 1)); return r + ":" + say(a); };
for (const x of [[1, 2], [1.5, "3", null], [], new Uint8Array(3).fill(7), new Float32Array([1.5, 300, -1]), { length: 2, 0: 5 }, "12"]) for (const at of [0, 1, 4, 5, 7, -1, undefined, 1.7, NaN]) for (const K of [Uint8Array, Float64Array, Uint8ClampedArray]) console.log(typeof x, at, g(K, x, at));

// other kinds over the same memory
for (const [K, L] of [[Uint8Array, Int8Array], [Uint8Array, Int16Array], [Int16Array, Uint8Array], [Float64Array, Int32Array], [Int32Array, Float32Array]]) for (const from of [0, 8, 16]) for (const at of [0, 1, 2, 3]) {
  const b = new ArrayBuffer(64); new Uint8Array(b).forEach((_, i, l) => l[i] = i * 7); const a = new K(b), c = new L(b, from, 4); console.log(K.name, L.name, from, at, t(() => (a.set(c, at), say(a)))); }
const near = new ArrayBuffer(16), le = new Uint8Array(near, 0, 8).fill(3), ri = new Uint8Array(near, 8, 8); for (const x of [le, new Int8Array(near, 0, 8), [5, 6]]) { ri.set(x); console.log(say(new Uint8Array(near))); }
console.log(n, bad);
