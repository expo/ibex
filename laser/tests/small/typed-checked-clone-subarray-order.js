const a = new Uint8Array([1, 2, 3, 4]);
const s = a.subarray(1);
const [a2, s2] = structuredClone([a, s]);
a2[1] = 99;
console.log(a2.buffer === s2.buffer, s2[0]);
