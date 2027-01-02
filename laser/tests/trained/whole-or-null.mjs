// Edge test for Round 28: fields typed (int32 | null) guarded to int by always_whole,
// including null deopt, float deopt, -0.0 deopt, NaN deopt, out-of-range int deopt, and exact int fast path!
class Holder {
  constructor() { this.id = null; }
}
const arr = [10, 20, 30, 40, 50];
function readIdx(h, mode) {
  if (mode === 1) return arr[h.id];
  return h.id + 100;
}
// Train on integers
const h = new Holder();
let sum = 0;
for (let i = 0; i < 200; i++) {
  h.id = i % 5;
  sum += readIdx(h, 1) + readIdx(h, 0);
}
console.log("int_sum:", sum);
// Now test deopt cases on the same field!
h.id = null;
console.log("null_add:", readIdx(h, 0), "null_idx:", readIdx(h, 1));
h.id = -0.0;
console.log("negzero_add:", Object.is(h.id, -0), readIdx(h, 0), readIdx(h, 1));
h.id = 2.5;
console.log("float_add:", readIdx(h, 0), "float_idx:", readIdx(h, 1));
h.id = NaN;
console.log("nan_add:", readIdx(h, 0), "nan_idx:", readIdx(h, 1));
h.id = 1e16;
console.log("big_add:", readIdx(h, 0));
