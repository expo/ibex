function mark(next, i, replacement) {
  for (;;) {
    if (i < 0) return i;
    if (3 < i) return i;
    const n = next[i];
    next[i] = replacement;
    i = n;
  }
}
function skip(next, i, replace) {
  for (;;) {
    if (i < 0) return i;
    if (3 < i) return i;
    const n = next[i];
    let j = n;
    if (n === 2) j = replace;
    next[i] = n + 1;
    i = j;
  }
}
for (const V of [Int32Array, Uint32Array]) {
  const xs = new V([1, 2, -1, -2147483648]);
  console.log(mark(xs, 0, -1.75), mark(xs, 3, 4294967298.25), xs.join());
  const ys = new V([1, 2, -1, -2147483648]);
  console.log(skip(ys, 0, 3), ys.join());
  console.log(skip(new V([2, -1, -1, -1]), 0, 4294967296));
}
function wide(next, i) {
  for (;;) {
    const p = next[i];
    const n = next[p * 2];
    if (n !== 2) return p;
    next[i] = 3;
    i = n;
  }
}
for (const V of [Int32Array, Uint32Array]) {
  const a = new V([2, -2147483648, 0, 0]);
  console.log(wide(a, 1), a.join());
}
