function select(words, scores, n, min, mask, out) {
  let k = 0;
  const cap = out.length;
  for (let i = 0; i < n; ++i) {
    if (words[i*2+1] !== 0 && scores[i*2] >= min && ((1 << words[i*2]) & mask) !== 0) {
      if (k < cap) { out[k] = i; k++; }
    }
  }
  return k;
}
let words = new Uint32Array([0,1,1,1,2,1,3,1,4,0,5,1,6,1,7,1]);
let scores = new Float64Array([3,0,2,0,NaN,0,6,0,4,0,5,0,6,0,8,0]);
let out = words.subarray(5);
for (let min of [2, "3", -1]) print(select(words, scores, 8, min, 255, out), out.join(","));
print(select(words, scores, 10, 0, 255, out));
print(select(words, scores, 8, 0, 255, new Uint32Array(2)));
print(select(words, scores, 8, 0, 255, new Int16Array(8)));
print(select(words, scores, 3.5, 0, 255, out));
let calls = 0, min = { valueOf() { calls++; words[3] = 0; return 0; } };
print(select(words, scores, 8, min, 255, out), calls, out.join(","));

function nonzero(values, n, out) {
  let k = 0;
  for (let i = 0; i < n; ++i) {
    if (values[i] !== 0) { out[k] = i; ++k; }
  }
  return k;
}
let data = new Uint32Array([0, 3, 0, 4294967295, 6, 8, 0, 1]);
for (const length of [0, 2, 8]) {
  const dst = new Uint32Array(length);
  print(nonzero(data, data.length, dst), dst.join(","));
}
function above(values, n, limit, dst) {
  let k = 0;
  for (let i = 0; i < n; ++i) {
    const v = values[i];
    if (v > limit) { dst[k] = v; k++; }
  }
  return k;
}
for (const values of [new Int32Array([-9, 2, -1, 257, 4]), new Float32Array([1.5, 2.5, NaN, -0, 300])]) {
  for (const dst of [new Uint8ClampedArray(5), new Int16Array(5), new Float64Array(5)]) {
    print(above(values, 5, -2, dst), dst.join(","), 1 / dst[2]);
  }
}
