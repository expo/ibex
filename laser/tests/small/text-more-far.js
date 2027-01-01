// More places than are remembered, long texts, and searches that would take forever if they looked at everything again.
let sum = 0; const add = (t) => { for (let i = 0; i < t.length; i++) sum = Math.imul(sum ^ t.charCodeAt(i), 16777619) >>> 0; sum = Math.imul(sum ^ t.length, 16777619) >>> 0; return sum; };
for (const n of [0, 1, 62, 63, 64, 65, 66, 127, 200, 1000]) for (const e of ["", "x", "é", "Ω"]) {
  const t = ("ab," + e).repeat(n) + "z"; let k = 0;
  console.log(n, e, add(t.split(",").join("|")), t.split(",").length, t.split(",", 64).length, t.split(",", 65).at(-1), t.split("b,", n).length, t.split("").length, add(t.replaceAll(",", "")), add(t.replaceAll(",", "Ω")), add(t.replaceAll("b,", "$'$`".slice(0, n < 100 ? 4 : 0))), add(t.replaceAll("", "-")), add(t.replaceAll("b", () => k++)), add(t.replaceAll("", () => "")), k, add(t.replaceAll(e, "q")), add(t.replaceAll("Ω", "o")), add(t.replaceAll("Ω", () => "o")));
}
const A = "a".repeat(1000000), W = A.slice(1) + "Ω", both = (t, x) => console.log(t.indexOf(x), t.lastIndexOf(x), t.includes(x), t.split(x).length, t.indexOf(x, 77), t.lastIndexOf(x, 5000));
const a = "a".repeat(499), l = [a + "b", "b" + a, a + "b" + a, "a".repeat(1000), "ab".repeat(500), a.slice(0, 400) + "b" + a.slice(0, 98) + "b" + a, "aab".repeat(300) + "a"];
for (const x of l) { both(A, x); both(A + "b", x); both("b" + A, x); both(W, x); both(A + "b" + a + "b" + a + "b", x); both("ab".repeat(400000), x); both("ab".repeat(300000) + "b" + "ab".repeat(100000), x); both("Ω" + "aab".repeat(200000), x); both(W + W, x + "Ω"); }
let s = 9; const r = (n) => (s = (Math.imul(s, 1103515245) + 12345) >>> 0, (s >>> 8) % n), naive = (t, x, at, d) => { for (; at >= 0 && at + x.length <= t.length; at += d) { let i = 0; while (i < x.length && t.charCodeAt(at + i) === x.charCodeAt(i)) i++; if (i === x.length) return at; } return -1; };
let wrong = 0, found = 0; // Periods of every kind, long enough that it gives up the quick way
for (let i = 0; i < 300; i++) {
  let p = ""; for (let k = 1 + r(6); k--;) p += "ab"[r(2)]; let x = p.repeat(200 / p.length | 0); if (r(2)) x = x.slice(0, r(190)) + "ab"[r(2)] + x.slice(r(190)); let t = p.repeat(9000 / p.length | 0); if (r(2)) t = t.slice(0, r(9000)) + "ab"[r(2)] + t.slice(r(9000)) + x + t; if (r(3) === 0) t = "Ω" + t; if (r(4) === 0) x = x.slice(0, 1 + r(40));
  const at = r(9000), y = t.indexOf(x, at), z = t.lastIndexOf(x, at); if (y !== naive(t, x, at, 1) || z !== naive(t, x, Math.min(at, t.length - x.length), -1)) { if (wrong++ < 5) console.log("wrong", i, y, z, t.length, x.length); } found += y + z;
}
console.log(wrong, found, sum);
