// Loops over rows, as s/many.lsr does them 64 turns at a time: what is written, where they end and what stops them in the middle must be as if done one by one.
const N = 1000, buf = new ArrayBuffer(N * 16), F = new Float64Array(buf), U = new Uint32Array(buf);
for (let i = 0; i < N; i++) { F[i * 2] = (i * 37 & 1023) / 4; U[i * 4 + 2] = i & 7; U[i * 4 + 3] = (i & 3) !== 0 ? 1 : 0; }
const sum = (l) => { let h = 7; for (let i = 0; i < l.length; i++) h = h * 31 + (l[i] === l[i] ? l[i] * 4 : 5) | 0; return h; };
function filter(f, u, len, min, mask, out, cap) { let n = 0; for (let i = 0; i < len; i++) { if (u[i * 4 + 3] !== 0 && f[i * 2] >= min && (1 << u[i * 4 + 2] & mask) !== 0) { if (n < cap) { out[n] = i; n++; } } } return n; }
function either(f, u, len, min, out) { let n = 0; for (let i = 0; i < len; i++) if (u[i * 4 + 2] === 3 || f[i * 2] < min) { out[n] = f[i * 2]; n++; } return n; }
function first(f, len, x) { for (let i = 0; i < len; i++) if (f[i * 2] === x) return i; return -1; }
function sums(f, u, len) { let s = 0, k = 0, m = -1, at = -1; for (let i = 0; i < len; i++) { if (u[i * 4 + 3] === 0) continue; const x = f[i * 2]; if (x > m) { m = x; at = i; } if (x > 100) s += x / 3; else k++; } return [s, k, m, at]; }
function branches(a, len) { let s = 0; for (let i = 0; i < len; i++) { let t = 0; if (a[i] > 10) t = a[i] - 10; else if (a[i] < -10) t = a[i] + 10; if (t !== 0) s = s + t | 0; } return s; }
function over(a, b, len) { let n = 0; for (let i = 0; i < len; i++) if (b[i] > 0) { a[i + 3] = b[i] + 1; n++; } return n; }
function top(a, x) { let n = 0; for (let i = 0; i < a.length; i++) if (a[i] >= x) n++; return n; }
function nots(a, len) { let n = 0, z = 0; for (let i = 0; i < len; i++) { if (!(a[i] < 5)) n++; if (a[i]) z++; } return [n, z]; }
const out = new Uint32Array(N), fout = new Float64Array(N), i32 = new Int32Array(N + 8), i8 = new Int8Array(N), big = new Uint32Array(N), list = [], holes = [];
for (let i = 0; i < N; i++) { i32[i] = (i * 7919 & 63) - 31; i8[i] = i * 5; big[i] = i * 2654435761; list.push(i % 9 === 0 ? NaN : i % 7 === 0 ? -0 : i * 0.25); holes.push(i & 15); }
delete holes[777];
const say = (...l) => console.log(...l);
for (let j = 0; j < 60; j++) {
  const see = j % 12 === 0 || j > 55;
  const a = filter(F, U, N, j * 4, 21, out, N), b = sum(out), c = filter(F, U, N - j, 5, 255, out, j * 3), d = sum(out);     // the cap is reached
  const e = either(F, U, N, j, fout), f = sum(fout), g = first(F, N, F[(j * 17 + 60) * 2 % (2 * N)]), h = first(F, N, -1);
  if (see) say(j, a, b, c, d, e, f, g, h, sums(F, U, N).join(), branches(i32, N), branches(i8, N), top(big, 2147483648 + j), top(i32, -31), top(list, 100));
  else { sums(F, U, N); branches(i32, N); branches(i8, N); top(big, 5); top(i32, 0); top(list, 7); }
  const n = nots(list, N), m = nots(holes, N), k = nots(i8, N + j);            // NaN, -0, a hole, and rows that aren't there
  if (see) say(n.join(), m.join(), k.join());
}
for (let j = 0; j < 40; j++) { const a = Int32Array.from(i32); over(a, a, N); const b = new Int32Array(N + 8); over(b, i32, N); if (j % 13 === 0) say(sum(a), sum(b)); }        // the loop reads what it has written
for (let j = 0; j < 40; j++) { const x = filter(F, U, N + (j > 30 ? j : 0), 3, 7, out, N); if (j > 28) say(x, out[5]); }
