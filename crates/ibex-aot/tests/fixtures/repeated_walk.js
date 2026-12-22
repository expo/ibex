(function () {
  function consume(next, tally, slot) {
    for (;;) {
      const n = next[slot];
      if (n < 0) return slot;
      if (n > 31) throw slot;
      const updated = tally[slot] + 1;
      next[slot] = -1;
      tally[slot] = updated;
      slot = n;
    }
  }
  function scan(next, tally, count, offset) {
    let sum = 0;
    for (let i = 0; i < count; ++i) {
      const j = (i + offset) & 7;
      sum += consume(next, tally, j) + tally[j];
    }
    return sum;
  }
  function show(next, tally, count, offset) {
    try {
      console.log(scan(next, tally, count, offset), next.join(), tally.join());
    } catch (e) {
      console.log("throw", e, next.join(), tally.join());
    }
  }
  show(new Int32Array([1,2,3,-1,5,6,7,-1]), new Float64Array(8), 290, 0);
  show(new Int32Array([1,2,3,-1,5,6,7,-1]), new Float64Array(2), 4, 0);
  show(new Int32Array([-1,2,3,99]), new Float64Array(4), 2, 0);
  show([1,2,3,-1], [0,0,0,0], 4, 0);
  show(new Int32Array([1,2,3,-1]), new Float64Array(4), 2, "0");
  const bytes = new ArrayBuffer(16);
  const overlap = new Int32Array(bytes,0,2);
  overlap[0] = 1;
  show(overlap, new Float64Array(bytes), 1, 0);
})();
