// indexOf() and includes() where one of the two texts, or both, need two bytes for a character
const w = "\u2028", texts = ["", "a", "abcabc", "x".repeat(7) + "y", "x".repeat(40) + "é" + "y".repeat(9), "x".repeat(40) + w + "y".repeat(9) + w, w, w.repeat(3), "ab".repeat(30) + "λab" + "ab".repeat(8) + "z", "é".repeat(20) + "ÿ"];
const needles = ["", "a", "b", "y", "xy", "é", "ÿ", w, w + "y", "yy" + w, "λ", "λab", "abλ", "abz", "\u0100", "z", "éÿ", "ÿ".repeat(3), "a" + w];
const wide = (s) => (s + w).slice(0, -1);
for (const t of texts) for (const n of needles) { const l = []; for (const [a, b] of [[t, n], [wide(t), n], [t, wide(n)], [wide(t), wide(n)]]) for (const from of [0, 1, 7, 8, 9, 39, 41, 1000, -3]) l.push(a.indexOf(b, from), a.includes(b, from) ? 1 : 0); l.push(t.lastIndexOf(n), t.split(n).length, t.replaceAll(n, "-").length); console.log(l.join(" ")); }
