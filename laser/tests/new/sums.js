// Loops along arrays from places that are sums, also from far outside of the array and near the end of exact integers.
const a = new Uint8Array(400); for (let i = 0; i < 400; i++) a[i] = (i * 7) % 11 < 9 ? 5 : i & 255;
function same(at, back, most) { let n = 0; for (; n < most && a[at + n] == a[at + n - back]; ++n); return n; }
function total(at, n, by) { let t = 0; for (let i = 0; i < n; i++) t = (t + a[at + i * 1 - by] + a[at - by + i]) | 0; return t; }
function down(at, n) { let t = 0; for (let i = n; i > 0; i--) t = (t * 3 + a[at - i]) | 0; return t; }
const out = []; const far = [0, 3, 50, 200, 390, 399, 400, 401, 2 ** 31, 2 ** 52 - 2, 2 ** 52, 2 ** 53 - 1, 2 ** 53, -1, -5, -(2 ** 52), -(2 ** 53)];
for (let r = 0; r < 40; r++) for (const x of far) { out.push(same(x, r % 13, 5 + r * 7), same(x + r, 1, 30), total(x, r, r % 5), down(x, r)); }
for (let r = 0; r < 300; r++) out.push(same(r, r % 9 + 1, 258), total(r, 60, 0), down(r, 20));
let h = 7; for (const x of out) { const s = String(x); for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) % 1000003; }
console.log(out.length, h, out.slice(0, 40).join(" "));
