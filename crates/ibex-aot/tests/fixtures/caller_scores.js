(function () {
  function root(next, scores, at) {
    for (;;) {
      const p = next[at];
      if (p === at) return at;
      const grand = next[p];
      const sum = scores[at] + scores[p];
      next[at] = grand;
      scores[at] = sum;
      at = grand;
    }
  }
  function sweep(next, scores, seed, total, n) {
    for (let i = 0; i < n; i++) {
      const slot = (i * 317 + seed) & 3;
      total += root(next, scores, slot) + scores[slot];
    }
    return total;
  }
  function run(scores, total) {
    const next = new Uint32Array([1, 2, 3, 3]);
    const result = sweep(next, scores, 0, total, 513);
    console.log(result, next.join(), scores.join());
  }
  run(new Float64Array([1, 2.5, -3, -0]), 0.25);
  run(new Float64Array([1, 2, -3]), 0);
  run(new Float64Array([1, 2, -3, 0, 5]), Infinity);
  const values = new Float64Array([0, 2, -3, 0]);
  // Negative NaN with high bits that would be a tag in a guest slot.
  const bits = new Uint32Array(values.buffer);
  bits[0] = 123;
  bits[1] = 0xffff0000;
  run(values, 0);
  console.log(bits[0], bits[1]);
})();
