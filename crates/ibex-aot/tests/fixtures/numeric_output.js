function samples(out, scale, limit) {
  let total = 0;
  for (let i = 0; i < out.length; i++) {
    const t = i * scale;
    const value = Math.exp(-t) * Math.cos(t) + Math.sin(t);
    if (Math.abs(value) < limit && Math.abs(t) < 3) break;
    out[i] = Math.max(0, value + 1);
    total = i + 1;
  }
  return total;
}
const a = new Float64Array(64);
const results = [samples(a, 0, 0), a[63], samples(a, 1, 0.9), samples(a, NaN, 0), a[53]];
function fold(left, right) {
  let total = 0;
  for (let i = 0; i < left.length; i++) {
    const weight = Math.max(0, 1 - left[i]);
    total += weight * right[i];
  }
  return total;
}
results.push(fold(new Float64Array(64), new Float64Array(64).fill(2)));
results.push(fold(new Float64Array(8), new Float64Array(3)));
function quantize(out, delta, limit) {
  for (let i = 0; i < out.length; i++) {
    const t = i * delta;
    if (Math.floor(t) < limit && Math.floor(i) < delta) break;
    out[i] = t;
  }
}
const q = new Float64Array(4).fill(-1);
quantize(q, 2, 1);
results.push(q[0]);
quantize(q, 2, 0);
results.push(q[3]);
function scale(out, src, factor) {
  for (let i = 0; i < out.length; i++) {
    const v = src[i];
    if (v < factor) break;
    out[i] = v * factor;
  }
}
scale(q, q, -0.5);
results.push(q[3]);
scale(q, new Float64Array([10]), 1);
results.push(q[0], q[1]);
samples(a, 0.25, 0);
results.push(a[3]);
if (!Object.isFrozen(Math)) {
  const saved = Math.exp;
  let calls = 0;
  Math.exp = () => { calls++; return 3; };
  results.push(samples(a, 0, 0), a[63], calls);
  Math.exp = saved;
}
console.log(results.join("|"));
