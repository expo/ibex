// Loops that only look how far two rows are the same.
function u8(a, p, q, n) { let k = 0; for (; k < n && a[p + k] == a[q + k]; ++k); return k }
function two(a, b, n) { let k = 0; while (k < n && a[k] === b[k]) k++; return k }
function wide(a, b, p, q, n) { let k = 0, m = 5; while (k < n) { if (a[p + k] !== b[q + k]) break; k++; m += 3 } return k * 1000 + m }
function from(a, p, q, end) { while (p < end && a[p] === a[q]) { p++; q++ } return p * 1000 + q }
function down(a, p, q, n) { let left = n, k = 0; for (; k < n && a[p + k] === a[q + k]; k++) left--; return left }
function back(a, p, q, n) { let k = 0; while (k < n && a[p - k] === a[q - k]) k++; return k }
function last(a, b, n) { let k = 0, x = -1; for (; k < n && a[k] === b[k]; k++) x = a[k]; return x }
let sum = 0, out = [];
const note = x => { sum = (sum * 31 + x) % 1000003 };
const bytes = new Uint8Array(400);
for (let i = 0; i < 400; i++) bytes[i] = i % 7 == 3 ? 200 : i % 5;
for (let i = 0; i < 100; i++) bytes[200 + i] = bytes[i];
for (let cut = 0; cut < 70; cut++) {
  const old = bytes[200 + cut]; bytes[200 + cut] ^= 129;
  for (let n = 0; n < 60; n += 1 + (cut & 3)) { note(u8(bytes, 0, 200, n)); note(from(bytes, 200, 0, 200 + n)); note(down(bytes, 1, 201, n)); note(back(bytes, 70, 270, n)) }
  bytes[200 + cut] = old;
}
out.push(sum);
// Beyond the end there is undefined, which is the same as undefined.
out.push(u8(bytes, 390, 395, 30), u8(bytes, 0, 200, 1000), u8(bytes, 400, 500, 20), u8(bytes, 0, 0, 500), u8(bytes, 3, 2, 50));
for (const Kind of [Int8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array]) {
  const a = new Kind(64), b = new Kind(64); let s = 0;
  for (let i = 0; i < 64; i++) a[i] = b[i] = i * 40503 - 7;
  for (let i = 0; i < 64; i++) { const old = b[i]; b[i] = old + 1; for (const n of [0, 1, 7, 8, 9, 31, 64]) { s = (s * 31 + two(a, b, n) + wide(a, b, 0, 0, n) + last(a, b, n)) % 1000003 } b[i] = old }
  s = (s * 31 + two(a, b, 64) + wide(a, b, 1, 1, 63) + wide(a, b, 1, 0, 63)) % 1000003;
  out.push(Kind.name + " " + s);
}
const f = new Float64Array(20), g = new Float64Array(20); f[9] = 0; g[9] = -0; f[12] = g[12] = NaN;
out.push(two(f, g, 20));
const x = new Uint8Array([255, 1, 2, 3, 4, 5, 6, 7, 8, 9]), y = new Int8Array([-1, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
out.push(two(x, y, 10), two(x, x, 10));
// The same with one kind of array each.
function i8(a, b, n) { let k = 0; for (; k < n && a[k] === b[k]; k++); return k }
function u16(a, b, p, n) { let k = 0; for (; k < n && a[p + k] === b[p + k]; k++); return k }
function i16(a, b, p, n) { let k = 0, m = 0; while (k < n) { if (a[p + k] !== b[k]) break; k++; m += 3 } return k * 1000 + m }
function i32(a, b, p, n) { let k = 0; while (k < n && a[p + k] == b[k]) ++k; return k }
function u32(a, b, n) { let k = 0; while (k < n && a[k] === b[k]) ++k; return k }
function f64(a, b, n) { let k = 0; while (k < n && a[k] === b[k]) ++k; return k }
function mixed(a, b, n) { let k = 0; while (k < n && a[k] === b[k]) ++k; return k }
const pair = (Kind, seed) => { const a = new Kind(80), b = new Kind(80); for (let i = 0; i < 80; i++) a[i] = b[i] = i * seed - 9; return [a, b] };
const A = pair(Int8Array, 3), B = pair(Uint16Array, 977), C = pair(Int16Array, 977), D = pair(Int32Array, 1 << 25), E5 = pair(Uint32Array, 1 << 26), F = pair(Float64Array, 1.5);
const m8 = new Uint8Array(80), s8 = new Int8Array(80); for (let i = 0; i < 80; i++) m8[i] = s8[i] = i < 40 ? i : 128 + i;
let t = 0; const put = x => { t = (t * 31 + x) % 1000003 };
for (let cut = 0; cut < 80; cut++) for (const n of [0, 2, 3, 8, 13, 33, 72, 80]) {
  for (const [, b] of [A, B, C, D, E5, F]) b[cut]++;
  put(i8(A[0], A[1], n)); put(u16(B[0], B[1], 3, n - 3)); put(i16(C[0], C[1], 0, n)); put(i32(D[0], D[1], 0, n)); put(u32(E5[0], E5[1], n)); put(f64(F[0], F[1], n)); put(mixed(m8, s8, n));
  for (const [, b] of [A, B, C, D, E5, F]) b[cut]--;
  put(i8(A[0], A[1], n)); put(u16(B[0], B[1], 3, n)); put(i16(C[0], C[1], 1, n)); put(i32(D[0], D[1], 0, n)); put(u32(E5[0], E5[1], n));
}
out.push(t);
console.log(out.join("\n"));
