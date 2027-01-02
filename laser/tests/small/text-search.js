// Check both sides of the vector and two-way cutoffs, reverse, overlaps,
// Latin-1 against wide text, wide against Latin-1 and periodic prefixes.
let seed = 642, sum = 11, bad = 0;
function rnd(n) { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n; }
function word(n, alpha) {
  let s = "";
  for (let i = 0; i < n; ++i) s += alpha[rnd(alpha.length)];
  return s;
}
function verify(s, t, a) {
  let first = -1, last = -1;
  for (let i = 0; i <= s.length - t.length; i++) {
    if (s.slice(i, i + t.length) !== t) continue;
    if (first < 0 && i >= a) first = i;
    if (i <= a) last = i;
  }
  let x = s.indexOf(t, a), y = s.lastIndexOf(t, a);
  if ((x !== first || y !== last) && bad++ < 5)
    console.log("wrong", JSON.stringify([s, t, a]), first, x, last, y);
  sum = (Math.imul(sum, 1009) + x * 7 + y) | 0;
}
for (let i = 0; i < 7000; i++) {
  let alpha = ["aaab", "aΩ", "é\u00ff", "zz\u0000Ω", "a", "abcde"][rnd(6)];
  let period = word(1 + rnd(20), alpha), n = 1 + rnd(96);
  let t = i % 2 ? word(n, alpha) : period.repeat(100).slice(0, n);
  let before = word(rnd(40), alpha), after = word(rnd(50), alpha);
  if (i % 4 === 0) before += "東";
  let s = before + t + after + t;
  verify(s, t, rnd(s.length + 1));
  verify(s, t, s.length);
  verify(s, t.slice(0, -1) + "!", rnd(s.length + 1));
  verify(s, "aΩ" + t, 0);
}
console.log("search", sum, bad);
for (let c of ["a", "Ω"]) {
  let big = c.repeat(999999) + "b", needle = c.repeat(999);
  console.log(big.indexOf(needle + "x"), big.lastIndexOf(needle + "x"),
    big.indexOf(needle + "b"), big.lastIndexOf(needle + "b"),
    big.lastIndexOf(needle), big.split(needle).length, big.replaceAll(needle, "!").length);
}
console.log(("xy".repeat(500000)).lastIndexOf("yx".repeat(500)));
