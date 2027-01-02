// Texts with a few units that need 16 bits, cut at both ends over and over.
const out = []; const W = ["\u0100", "\u20ac", "\ud83d\ude00", "\uffff", "\u00ff"];
function eat(s, by) { let n = 0, seen = 0; while (s) { n += s.length; seen = (seen * 31 + s.charCodeAt(0) + s.charCodeAt(s.length - 1)) % 1000003; s = s.substring(by); if (s === s.slice(0) && s.length > 5 && s.slice(-3) === s.substr(s.length - 3)) n++; } return n + ":" + seen; }
function bite(s, by) { let k = ""; while (s.length > by) { k += s[s.length - 1]; s = s.slice(0, -by); } return k + s; }
for (let r = 0; r < 260; r++) {
  let s = ""; for (let i = 0; i < r; i++) s += i % 67 === r % 67 ? W[(i + r) % 5] : String.fromCharCode(97 + (i * 7 + r) % 26);
  out.push(eat(s, 1 + r % 9), bite(s, 1 + r % 7));
  for (const [a, b] of [[0, 1], [1, r], [r >> 1, r], [3, 70], [r - 65, r - 1], [64, 128]]) { const t = s.substring(a, b); out.push(t.length, t === [...t].join(""), encodeURIComponent(t.replace(/[\ud800-\udfff]/g, "?"))); }
  const m = new Map(); for (let i = 0; i + 4 < r; i += 3) m.set(s.slice(i, i + 4), i); out.push(m.size, m.get(s.substring(0, 4)));
}
let t = 7; for (const x of out) { const s = String(x); for (let i = 0; i < s.length; i++) t = (t * 31 + s.charCodeAt(i)) % 1000003; }
console.log(out.length, t); for (let i = 0; i < 12; i++) console.log(encodeURIComponent(String(out[i * 397 % out.length]).replace(/[\ud800-\udfff]/g, "?")).slice(0, 200));
