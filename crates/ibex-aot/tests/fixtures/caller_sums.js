(function () {
  function drain(next, slot) {
    for (;;) {
      const n = next[slot];
      if (n < 0) return slot;
      if (n > 31) throw slot;
      next[slot] = -1;
      slot = n;
    }
  }
  function sweep(next, seed, total, end) {
    for (let i = 0; i < end; ++i) {
      const slot = (i * 47 + seed) & 7;
      total += drain(next, slot);
    }
    return total;
  }
  function check(seed, total, end) {
    const next = new Int32Array([1,2,3,-1,5,6,7,-1]);
    console.log(sweep(next, seed, total, end), next.join());
  }
  check(1, 2147483646, 257);
  check(0, 4503599627370496, 4);
  check(2147483647, 0, 6);
  check(-0.5, 1.25, 5);
  check(0, 9007199254740991, 4);
  check(0, "x", 4);
  const broken = new Int32Array([-1,99,1,0,0,0,2,6]);
  try {
    sweep(broken, 0, 9, 4);
  } catch (e) {
    console.log("throw", e, broken.join());
  }
})();
