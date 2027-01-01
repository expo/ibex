// Loops around loops, lazy ones with few turns, groups inside of what looks around with references to them, and empty bodies: what goes wrong if a register, a
// counter or something to be tried later isn't put back. SUMS has what Node says for each hundred. SLOW: the numbers of those that take very many steps are left out.
const SEED = 4, HUNDREDS = 30, SUMS = [653385477, 2455967009, 3948044310, 3413225810, 3533614800, 2491042776, 979672051, 1777023093, 4137730055, 1854398622, 3482546036, 2752868427, 1399232997, 2837134240, 4258099747, 812197230, 1354346773, 3855850380, 3651410097, 4101761223, 4009004080, 2992066971, 3594254429, 1126562799, 1957222407, 760531439, 1512294802, 142941940, 4218215720, 3982751803], SLOW = [55, 129, 206, 212, 309, 394, 423, 623, 1007, 1397, 1576, 1596, 1678, 2188, 2211, 2384, 2749];
let st = SEED * 7919 + 13 >>> 0;
const rnd = n => { st = Math.imul(st ^ st >>> 15, 0x2c1b3c6d) + 0x9e3779b9 >>> 0; let x = Math.imul(st ^ st >>> 12, 0x297a2d39) >>> 0; return ((x ^ x >>> 15) >>> 0) % n; }, pick = l => l[rnd(l.length)];
let flags, groups, open, wide;
const Q = ["{0,2}?", "{2}", "{2,4}", "{2,4}?", "{0,2}", "*", "*?", "+", "+?", "?", "??", "{1,2}?", "{2,}", "{2,}?", "{0,3}", "{0}", "{3}", "{1,}?", "{40,41}", "{0,60}?"];
const one = () => pick(wide ? ["a", "b", "😀", "[😀-😅]", "é", "[^b]", ".", "\\w", "ſ", "[a😀]", "\\W"] : ["a", "b", "a", "b", "[ab]", "[^b]", ".", "\\w", "\\d", "s", "\\W", "[^]"]);
const ref = () => groups ? "\\" + (1 + rnd(groups)) : one();
function atom(d) {
  const k = rnd(d > 0 ? 22 : 7);
  if (k < 5) return one(); if (k < 7) return ref();
  if (k < 11) { groups++; return "(" + alt(d - 1) + ")"; } if (k < 14) return "(?:" + alt(d - 1) + ")";
  if (k < 15) { groups++; return "()"; } if (k < 16) { groups++; return "(" + alt(d - 1) + "|)"; } if (k < 17) return pick(["(?:)", "(?:|a)", "\\b", "\\B", "^", "$"]);
  const look = pick(["(?!", "(?!", "(?<=", "(?=", "(?<!"]); let g = ++groups, x = "(" + alt(d - 1) + ")" + (rnd(2) ? pick(Q) : ""); x = rnd(3) ? x + "\\" + g + (rnd(2) ? pick(Q) : "") : "\\" + g + (rnd(2) ? pick(Q) : "") + x; return look + x + ")" + (rnd(3) ? "" : "\\" + g);
}
const row = d => Array.from({ length: 1 + rnd(3) }, () => { const a = atom(d); return /^\(\?<?[!=]|^\\[bB]$|^[$^]$/.test(a) ? rnd(3) ? a : "(?:" + a + ")" + pick(Q) : rnd(3) ? a + pick(Q) : a; }).join("");
const alt = d => { let s = rnd(12) ? row(d) : ""; while (!rnd(4)) s += "|" + (rnd(5) ? row(d) : ""); return s; };
function next() { for (;;) {
  wide = !rnd(3); groups = 0; flags = pick(["", "", "d", "g", "y", "i"]) + (wide ? pick(["u", "v", ""]) : pick(["", "", "u"])) + pick(["", "s", "m"]); const src = alt(3);
  let t = ""; for (let i = rnd(9); i > 0; i--) t += pick(wide ? ["a", "b", "😀", "é", "ſ", "a"] : ["a", "b", "a", "b", "1", "s"]);
  if (src.length > 160 || /[uv]/.test(flags) && /\(\?<?[!=]|\\[bB]/.test(src) && /[\ud800-\udfff]/.test(t)) continue; // V8 looks between the halves of a character
  return [src, flags, t, rnd(4) ? 0 : rnd(4)];
} }
const show = x => JSON.stringify(x, (k, v) => v === undefined ? "?u" : v), whole = m => m && [m.index, [...m], m.indices && [...m.indices]];
function check([src, flags, t, last], k) {
  if (SLOW.includes(k)) return "slow"; let r; try { r = new RegExp(src, flags); } catch (e) { return e.name; }
  const all = []; r.lastIndex = last; all.push(whole(r.exec(t)), r.lastIndex); r.lastIndex = last; all.push(r.test(t), t.split(r, 20), t.replace(r, "<$&:$1:$2>"), r.lastIndex); r.lastIndex = last; const m = t.match(r); all.push(m && [...m], t.search(r)); return show(all);
}
const hash = s => { let h = 0x811c9dc5; for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 0x01000193) >>> 0; return h; };
let bad = 0;
for (let h = 0; h < HUNDREDS; h++) {
  const l = []; let sum = 0; for (let i = 0; i < 100; i++) { const c = next(), x = check(c, h * 100 + i); l.push(show(c) + " " + x); sum = Math.imul(sum, 31) + hash(x) >>> 0; }
  if (typeof WANT !== "undefined") WANT.push(sum); else if (sum !== SUMS[h] && bad++ < 2) { console.log("hundred", h, "is", sum); l.forEach((x, i) => console.log(h * 100 + i, x)); }
}
console.log(HUNDREDS, "hundreds,", bad, "differ");
