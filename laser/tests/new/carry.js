// Sums that go from one turn of a loop to the next.
function am(a, w, x, c, n) { let i = 0, j = 0; const xl = x & 0x3fff, xh = x >> 14; while (--n >= 0) { let l = a[i] & 0x3fff; const h = a[i++] >> 14, m = xh * l + h * xl; l = xl * l + ((m & 0x3fff) << 14) + w[j] + c; c = (l >> 28) + (m >> 14) + xh * h; w[j++] = l & 0xfffffff; } return c; }
function sums(a, k) { let s = 0, t = 1, u = 5; for (let i = 0; i < a.length; i++) { s = s + (a[i] & 255) + i; t = (a[i] & 15) - t - (i & 7) + 3; u = (u - (a[i] & 3) - (t & 7) + k) | 0; if (i % 5 === 4) s = s - (t & 3) - (u & 3); } return s * 7 + t * 3 + u; }
function nested(a) { let s = 0; for (let i = 0; i < 20; i++) { const b = a[i] & 63; for (let j = 0; j < 9; j++) { s = b - (s & 1023) + (a[j] & 31) + (i ^ j); } s = (s & 511) + b + i + j2(i); } return s; }
function j2(i) { return i & 3; }
function two(n) { let a = 1, b = 2, r = 0; for (let i = 0; i < n; i++) { const c = (a & 0xffff) + (b & 0xffff) + (i & 3) + (i >> 2); a = b; b = c; r = (r + c) & 0xffffff; } return r + a - b; }
function breaks(a) { let s = 0; for (let i = 0; i < a.length; i++) { const x = a[i]; s = s + (x | 0) + i; if (typeof x === "string") s += x.length; if (s > 1e6) s = s - 1e6 - i; } return s; }
function far(n) { let s = 9007199254740000, d = 0; for (let i = 0; i < n; i++) { s = s + (i & 3) + 1; d = d - (i & 1) - 0; } return [s, Object.is(d, -0), d]; }
const a = [], w = []; for (let i = 0; i < 40; i++) { a.push((i * 7919777) & 0xfffffff); w.push((i * 104729) & 0xfffffff); }
let c = 0, t = 0;
for (let k = 0; k < 2000; k++) { c = am(a, w, (k * 7777) & 0xfffffff, c & 7, 37); t = (t + c + sums(a, k & 7) + nested(w) + two(50) + breaks(a)) & 0x3fffffff; }
console.log(c, t, w.join());
const mixed = [1, 2, "abc", 4.5, null, 7]; for (let k = 0; k < 50; k++) t += breaks(mixed); console.log(t);
console.log(far(700).join(), am([1, 2, , 4], [1, 2, 3], 99999, 3, 3), am([1, 2], [1, 2, 3], 99999, 3, 3), sums([1.5, -2.5, NaN], 2), sums([], 1));
