// Loops with a second copy that checks everything once: early ends, strides, and limits so large that the place of the last turn does not fit 64 bits.
const out = [], N = 1000;
function find(a, n, x) { let j = 0; for (let i = 0; i < n; i++, j += 524288) { if (a[j] === x) return i; if (i > 40) return -2; } return -1; }
const a = new Float64Array(N); for (let i = 0; i < N; i++) a[i] = i + 1;
let s = 0; for (let k = 0; k < 300; k++) s += find(a, 5 + (k & 3), 1) + find(a, 7, 5000);
out.push(s, find(a, 35184372088833, 5000), find(a, 35184372088833, 0), find(a, 2 ** 53, 7), find(a, 2147483649, 7));
function strideFind(a, n, k0, x) { let i = 0; for (; i < n && a[i * 1024 + k0] !== x; i++) if (i > 60) break; return i; }
for (let k = 0; k < 300; k++) s += strideFind(a, 1 + (k & 1), k, 3); out.push(s, strideFind(a, 2 ** 43, 1, -1), strideFind(a, 2 ** 53, 0, -1));
function twice(a, n) { let t = 0; for (let i = 0; i < n; i++) { const x = a[i * 1024 + i * 1024]; if (x === undefined) break; t += x; if (i > 9) break; } return t; }
for (let k = 0; k < 300; k++) s += twice(a, 1); out.push(s, twice(a, 2 ** 53 - 1));
// Down, with a stride, from both ends, and where the last place is the first of the array or the one before it.
function down(a, n) { let t = 0; for (let i = n - 1; i >= 0; i--) { if (a[i] === 7) t += 1000; else t += a[i * 2] | 0; } return t; }
function mirrored(a, n) { let t = 0; for (let i = 0; i < n; i++) { t = t * 3 + a[(n - 1) * 2 + i * -2] | 0; if (t === 12345) break; } return t; }
function odd(a, n) { let t = 0; for (let i = 0; i < n; i += 3) { if (a[i * 5 + 4] > 900) break; t += a[i * 5 + 4]; } return [t, n]; }
for (let k = 0; k < 200; k++) s += down(a, k) + mirrored(a, k) + odd(a, k)[0]; out.push(s, down(a, 600), mirrored(a, 500), mirrored(a, 501), odd(a, 1000).join());
// One buffer under two kinds of lists: what is written has to be seen by the next turn.
const buf = new ArrayBuffer(800), f = new Float64Array(buf), u = new Uint8Array(buf), w = new Uint32Array(buf);
function overlap(u, w, n) { let c = 0; for (let i = 0; i < n; i++) { if (u[i] < 200) { w[c * 2 % 200] = i * 77 + u[i]; c++; } if (u[i] === 255) break; } return c; }
for (let k = 0; k < 100; k++) { for (let i = 0; i < 800; i++) u[i] = i * (k + 3); s = s * 7 + overlap(u, w, 700 + k) | 0; } out.push(s, u.slice(0, 20).join(), overlap(u, w, 2000));
// Writes beyond the end and to places that are none; a counter that goes past the end of what is written.
function keep(a, o, n, min) { let c = 0; for (let i = 0; i < n; i++) if (a[i] >= min) { o[c] = i; c += 2; } else { o[c - 1] = -i; } return c; }
const o8 = new Uint8Array(64), of = new Float32Array(64); for (let k = 0; k < 200; k++) s = s + keep(a, o8, k * 2, k) + keep(a, of, 1000, 990 - k) | 0; out.push(s, o8.join(), of.join());
// Lists of BigInts refuse numbers.
const big = new BigInt64Array(64); function toBig(a, o, n) { let c = 0; for (let i = 0; i < n; i++) if (a[i] > 5) { o[c] = i; c++; } return c; }
try { for (let k = 0; k < 50; k++) out.push(toBig(a, big, 4)); out.push(toBig(a, big, 20)); } catch (e) { out.push(e.constructor.name); }
// The same list by two ways, or two lists: a branch in the loop chooses.
function choose(a, b, n, m) { let t = 0; for (let i = 0; i < n; i++) { let l = a; if (i % 3 === m) l = b; t += l[i]; if (t > 1e6) break; } return t; }
const b = new Float64Array(500).fill(0.5); for (let k = 0; k < 200; k++) s += choose(a, a, k, 1) + choose(a, b, k, k % 4); out.push(s, choose(a, b, 700, 1), choose(b, a, 1000, 5));
// What is found in the last turn, in none, and before the copy is worth it.
function same(b, i, d, m) { let l = 0; for (; l < m && b[i + l] === b[i + l - d]; ++l); return l; }
const r = new Uint8Array(300); for (let i = 0; i < 300; i++) r[i] = i % 7; r[250] = 99;
for (let k = 0; k < 300; k++) s = s * 5 + same(r, 7, 7, k) | 0; out.push(s, same(r, 7, 7, 400), same(r, 251, 7, 100), same(r, 3, 7, 10), same(r, 251, 1, 5), same(r, 7, 7, 243), same(r, 7, 7, 244));
console.log(out.join("\n"));
