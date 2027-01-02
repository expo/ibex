// Typed arrays in loops whose buffer goes away, by turns, in calls and in functions that are handed in.
const log = [];
function sum(a, n, f) { let s = 0; for (let i = 0; i < n; i++) { const x = a[i]; s += x === undefined ? 1000 : x; if (f) f(i); } return s; }
function fill(a, n, f) { for (let i = 0; i < n; i++) { a[i] = i * 3; if (f) f(i, a.length); } return a.length; }
function both(a, b, n, g) { let s = 0; for (let i = 0; i < n; i++) { for (let j = 0; j < 3; j++) { if (a[i + j] == b[i]) s++; b[i] = a[j] + s; } if (i % 7 == 3) s += g(i); } return s; }
function late(p, n) { const a = p || new Uint8Array(n); let k = 0; while (k < n) { if (k > 4) { a[k] = a[k - 1] + a[k - 2]; } else a[k] = 1; k++; } return a[n - 1]; }
function swap(a, b, n) { let s = 0; for (let i = 0; i < n; i++) { s = s * 3 + a[i] & 0xffffff; const t = a; a = b; b = t; } return s; }
function views(buf, n) { let s = 0; const w = new Uint16Array(buf); for (let i = 0; i < n; i++) { const v = new Uint8Array(buf, i, 4); for (let k = 0; k < v.length; k++) { s += v[k]; v[k] = s; } w[i]++; } return s; }
function hold(o, n) { let s = 0; for (let i = 0; i < n; i++) { s += o.a[i]; if (i == 2) o.a = new Uint8Array([9, 9, 9, 9, 9, 9, 9, 9]); } return s; }
function tries(a, n, f) { let s = 0; for (let i = 0; i < n; i++) { try { f(i); s += a[i]; } catch (e) { s += a.length; a[i] = 5; } } return s; }
function* gen(a, n) { for (let i = 0; i < n; i++) { const got = yield a[i]; if (got) a[i] = got; } return a.length; }
async function waits(a, n, f) { let s = 0; for (let i = 0; i < n; i++) { s += a[i] ?? 100; if (i == 1) await null; f(i); } return s; }
for (let r = 0; r < 40; r++) {
  const a = new Uint8Array(16), b = new Uint8Array(16), i32 = new Int32Array(16), f = new Float64Array(16);
  fill(a, 16); fill(i32, 16); fill(f, 16); fill(b, 16);
  log.push(sum(a, 18), sum(i32, 16), sum(f, 17), both(a, b, 13, i => i), late(null, 12), late(a, 9), swap(a, b, 16), views(a.buffer, 5), hold({ a: b }, 8));
  log.push(tries(a, 16, i => { if (i % 5 == 0) throw i; }));
  const g = gen(b, 5); let y = g.next(); while (!y.done) { log.push(y.value); y = g.next(y.value & 1); } log.push(y.value);
  // The buffer goes in the middle of a loop.
  const c = new Uint8Array(16), d = new Int32Array(16), e = new Uint8Array(16); fill(c, 16); fill(d, 16); fill(e, 16);
  let got = null;
  log.push(sum(c, 16, i => { if (r > 30 && i == 6) got = c.buffer.transfer(); }));
  log.push(c.length, got ? got.byteLength : -1);
  log.push(fill(d, 16, i => { if (r > 33 && i == 9) structuredClone(d.buffer, { transfer: [d.buffer] }); }), d[3]);
  log.push(both(e, d, 13, i => { if (r > 35 && i == 10) got = e.buffer.transfer(64); return e.length; }));
  log.push(tries(new Uint8Array(got || 8), 8, i => { if (r > 32 && i == 3 && got) { got.transfer(); throw 1; } }));
}
const w = new Uint8Array(8).fill(3);
waits(w, 8, i => { if (i == 4) w.buffer.transfer(); }).then(s => { console.log(s, w.length); });
console.log(log.length, log.reduce((s, x) => (s * 31 + (x === undefined ? 7 : x)) % 1000003, 1));
for (let k = 0; k < 40; k++) console.log(k, log.slice(k * log.length / 40, (k + 1) * log.length / 40).join(" "));
