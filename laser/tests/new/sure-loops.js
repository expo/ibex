// Loops along arrays, with everything that can be different from what a look at the start says.
function am(i, x, w, j, c, n, a) { const xl = x & 0x3fff, xh = x >> 14; while (--n >= 0) { let l = a[i] & 0x3fff; const h = a[i++] >> 14, m = xh * l + h * xl; l = xl * l + ((m & 0x3fff) << 14) + w[j] + c; c = (l >> 28) + (m >> 14) + xh * h; w[j++] = l & 0xfffffff; } return c; }
const ints = (n, k) => { const a = []; for (let i = 0; i < n; i++) a[i] = (i * 7919 * k + 13) & 0xfffffff; return a; };
let s = 0; for (let k = 0; k < 40; k++) { const a = ints(30, k + 1), w = ints(70, k + 2); s += am(0, 123456 + k, w, k % 30, k, 30, a) + w[35]; } console.log(s);
{ const a = ints(10, 3), w = ints(10, 5); console.log(am(0, 77, w, 0, 0, 10, w), w.join()); console.log(am(0, 77, w, 5, 0, 9, a), w.length, w.join()); }
{ const a = ints(12, 3), w = ints(12, 5); delete a[7]; delete w[9]; console.log(am(0, 99, w, 0, 0, 12, a), w.join(), 7 in a); console.log(am(3, 99, w, 1, 0, 11, a), w.length); }
const sum = (a) => { let t = 0; for (let i = 0; i < a.length; i++) t += a[i]; return t; }, down = (a) => { let t = 0; for (let i = a.length - 1; i >= 0; i--) t = t * 0.5 + a[i]; return t; };
const halves = (n) => { const a = []; for (let i = 0; i < n; i++) a.push(i / 2); return a; };
for (const a of [halves(20), halves(5), ints(20, 1), [], [1.5, , 3, 4, 5, 6, 7, 8, 9], [1, 2, 3, 4, 5, 6, undefined, 8]]) console.log(sum(a), down(a));
const f = new Float64Array(24).map((_, i) => i * 1.25), g = new Int16Array(24).map((_, i) => i * 1000), b = new Uint8Array(24);
const mix = (o, x, y, k, n) => { for (let i = 0; i < n; i++) o[i] = x[i + k] * 2 + y[i]; return o; };
console.log(mix(b, f, g, 0, 24).join(), mix(new Float64Array(24), f, g, 2, 24).join(), mix(g, f, g, 0, 24).join(), mix(new Float32Array(9), f, g, 1, 9).join());
const steps = (a, by) => { let t = 0; for (let i = 0; i < a.length; i += 3) t += a[i]; for (let i = a.length - 1; i > 0; i -= 2) t -= a[i]; for (let i = 0; i <= by; i++) t += a[i * 1] || 0; return t; };
console.log(steps(halves(31), 30), steps(halves(31), 40), steps(halves(8), 3));
const move = (a, n) => { for (let i = 0; i < n; i++) a[i + 1] = a[i]; return a; }; console.log(move(ints(12, 1), 11).join(), move(ints(12, 1), 14).length, move(halves(12), 10).join());
const find = (a, x) => { for (let i = 0; i < a.length; i++) if (a[i] === x) return i; return -1; }; console.log(find(ints(50, 1), 13), find(ints(50, 1), 14), find(halves(50), 20.5));
const some = (a, c) => { let t = 0; for (let i = 0; i < a.length; i++) { if (i % 3 === c) t += a[i]; else if (a[i] > 5) t -= 1; } return t; }; console.log(some(halves(30), 1), some([1, 2, 3, 4, , 6, 7, 8, 9, 10], 1), some(ints(9, 1), 0));
const grid = (a, w, h) => { let t = 0; for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) { t += a[y * w + x] * (x + 1); a[y * w + x] = t; } return t; }; console.log(grid(halves(96), 12, 8), grid(halves(90), 12, 8), grid(ints(64, 1), 8, 8));
const far = (a, i, n) => { let t = 0; for (let k = 0; k < n; k++) t += a[i - k]; return t; }; console.log(far(halves(30), 20, 10), far(halves(30), 6, 10), far(halves(30), 35, 10), far(halves(30), -1, 8));
const swap = (a, b, n) => { for (let i = 0; i < n; i++) { const t = a[i]; a[i] = b[n - 1 - i]; b[n - 1 - i] = t; } return a.join() + "|" + b.join(); }; { const a = halves(9), c = ints(9, 2); console.log(swap(a, halves(9), 9), swap(c, c, 9)); }
const same = (n) => { const a = ints(20, 1); let b = a, t = 0; for (let i = 0; i < n; i++) { t += b[i]; if (i === 9) b = halves(40); } return t; }; console.log(same(8), same(20));
const big = (a, n) => { let t = 0; for (let i = n; i < n + 9; i++) t += a[i] ?? 1; return t; }; console.log(big(ints(20, 1), 3), big(ints(20, 1), 15), big(ints(20, 1), 2 ** 40));
// Gaps that a loop finds on its way, at the start, in the middle and at the end, and what it did up to there.
{ const fill = (a, n) => { for (let i = 0; i < n; i++) if (i !== 4) a[i] = i * 3; return a; }, run = (a, w, n) => { let c = 1; for (let i = 0; i < n; i++) { w[i] = (a[i] + w[i] + c) & 0xffff; c = (c + a[i]) & 7; } return c; };
for (const n of [0, 1, 3, 4, 5, 9]) { const a = fill([], 9), w = ints(9, 2); console.log(run(a, w, n), w.join()); } const w = ints(9, 2); w[8] = undefined; delete w[0]; console.log(run(ints(9, 1), w, 9), w.join()); }
{ const a = halves(12), log = []; delete a[6]; const go = (a) => { let t = 0, n = 0; for (let i = a.length - 1; i >= 0; i--) { n++; t += a[i]; if (t !== t) { log.push(i, n); t = 0; } } return t; }; console.log(go(a), log.join(), go(halves(12)), go([1, 2, , , 5, 6.5, 7])); }
