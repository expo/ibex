function u16(a, b, p, n) { let k = 0; for (; k < n && a[p + k] === b[p + k]; k++); return k }
const pair = (Kind, seed) => { const a = new Kind(80), b = new Kind(80); for (let i = 0; i < 80; i++) a[i] = b[i] = i * seed - 9; return [a, b] };
const A = pair(Int8Array, 3), B = pair(Uint16Array, 977), C = pair(Int16Array, 977), D = pair(Int32Array, 3), F = pair(Float64Array, 1.5);
let S = 0;
for (let cut = 0; cut < 80; cut++) for (const n of [72, 80]) S = (S * 31 + u16(B[0], B[1], 3, n)) % 1000003;
console.log(S);
