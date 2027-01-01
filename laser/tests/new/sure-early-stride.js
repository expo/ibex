function matchLen(buf, i, dif, ml) {
  let nl = 0;
  for (; nl < ml && buf[i + nl] === buf[i + nl - dif]; ++nl);
  return nl;
}
function filterMulti(f64, u32, len, minScore, catMask, outIdx) {
  let outCount = 0;
  const cap = outIdx.length;
  for (let i = 0; i < len; i++) {
    if (u32[i * 4 + 3] !== 0 && f64[i * 2] >= minScore && (1 << u32[i * 4 + 2] & catMask) !== 0) {
      if (outCount < cap) {
        outIdx[outCount] = i;
        outCount++;
      }
    }
  }
  return outCount;
}
// 1. Early-exit matchLen: 0 matches, partial matches, full ml matches, near-end bounds fallback
const b = new Uint8Array(64);
for (let i = 0; i < 64; i++) b[i] = i % 13;
b[20] = 99;
const r1 = [
  matchLen(b, 13, 13, 20),  // stops at nl=7 (b[20] != b[7])
  matchLen(b, 13, 13, 5),   // hits ml=5 full exit
  matchLen(b, 20, 13, 10),  // stops immediately at nl=0
  matchLen(b, 50, 13, 20),  // out-of-bounds ml=20 (50+19 >= 64 -> falls back to slow loop!)
  matchLen(b, 13, 13, 2),   // ml < FEW (2 < 3 -> slow loop)
];

// 2. Constant-stride multi-branch filterMulti: normal + outIdx shorter than matches + u32 shorter than len*4 (fallback!)
const N = 40;
const ab = new ArrayBuffer(N * 16);
const f64 = new Float64Array(ab);
const u32 = new Uint32Array(ab);
for (let i = 0; i < N; i++) {
  f64[i * 2] = 1000 + (i * 37 % 1000);
  u32[i * 4 + 2] = i & 7;
  u32[i * 4 + 3] = (i % 3 === 0) ? 0 : 1;
}
const outFull = new Uint32Array(N);
const cFull = filterMulti(f64, u32, N, 1400, 0b10101, outFull);
const outSmall = new Uint32Array(3);
const cSmall = filterMulti(f64, u32, N, 1400, 0b10101, outSmall);
// Out-of-bounds len > N: slow loop handles undefined/NaN safely
const outOob = new Uint32Array(N);
const cOob = filterMulti(f64, u32, N + 2, 1400, 0b10101, outOob);

console.log(JSON.stringify({ r1, cFull, head: Array.from(outFull.slice(0, 6)), cSmall, outSmall: Array.from(outSmall), cOob }));
