// Short expressions that take the quick ways (a run of a set, a literal, one character, a look behind, what follows a run), with texts whose runs end
// just before, at and after 16 and 32 characters, since that many are looked at together. A line for each hundred: a sum of all that came out.
let s = 7919;
const R = n => { s = Math.imul(s ^ s >>> 15, 0x2c1b3c6d) + 0x9e3779b9 >>> 0; return (Math.imul(s ^ s >>> 12, 0x297a2d39) >>> 8) % n; }, P = l => l[R(l.length)];
const E = ["\\w+", "\\s+", "[a-c]+", "[^a]+", "[^,\\n]+", "\\S+", "\\d+", "a+", "[ab]+?", "[^x]*", "\"[^\"]*\"", "abc", "ab", "a", "cab", "abca", "ä", "aä",
  "„a", "\\n", "[€„]+", "[^€]+", "\\p{L}+", "[😀a]+", "😀", "😀+", ".+", "a.*c", "a.*?c", "a[^b]*b", "\\b\\w+\\b", "\\b[a-c]\\w*", "\\bab", "\\Bab", "(?<=a)b",
  "(?<!a)b", "(?<=„)[a-c]", "a*b", "a?b", "(?:ab)+", "(a+)b", "^a+", "a+$", "[a-c]+$", "a{3}", "[ab]{2,5}", "[ab]{16,}", "\\w{17}", "ab|cd|ef",
  "aaaaaaaaaaaaaaaab", "\\W+", "[^\\w]", "\\ud83d", "\\ud83d+", "\\ude00", "[\\ud83d]+", "[^\\ud83d]+", ".", "(?=a)a+", "\\s*$", "\\s+$", "[ac]*b", "😀\\b", "😀a", "\\u{1f600}(?=a)", "€", "„", "\\n\\b", "ab\\b", "aſ", "[^€]"];
const NARROW = ["a", "b", "c", "a", "b", "c", "ab", "abc", " ", "\n", ",", "\"", "x", "1"], WIDE = ["ä", "„", "€", "😀", "\ud83d", "\ude00", "é", "ſ", "¬", "\x1e"];
const FLAGS = ["", "g", "y", "u", "gu", "i", "gi", "v", "iu", "m", "s", "gy", "yu", "gv"], TIMES = [0, 1, 1, 2, 3, 7, 8, 14, 15, 16, 17, 31, 32, 33, 47];
const add = (h, t) => { t = String(t); h = Math.imul(h ^ t.length, 16777619); for (let i = 0; i < t.length; i++) h = Math.imul(h ^ t.charCodeAt(i), 16777619); return h >>> 0; };
let fit = 0;
for (let hundred = 0; hundred < 80; hundred++) {
  let sum = 0;
  for (let i = 0; i < 100; i++) {
    const wide = R(3); let t = "";
    for (let k = R(7); k >= 0; k--) { t += P(wide === 1 ? [...NARROW, ...WIDE] : wide === 2 ? [...NARROW, "ä", "é", "¬", "\x1e"] : NARROW).repeat(P(TIMES)); if (R(3) === 0) t += P(NARROW); }
    const r = new RegExp(P(E), P(FLAGS)), at = P([0, 0, 0, 1, 2, 15, 16, 17, 40]); r.lastIndex = at;
    const m = r.exec(t); if (m) fit++;
    sum = add(sum, m ? m.index + "|" + m.join("|") : "null"); sum = add(sum, r.lastIndex); r.lastIndex = at;
    sum = add(sum, r.test(t)); sum = add(sum, t.split(r).join("|")); r.lastIndex = at; sum = add(sum, t.replace(r, "<$&>")); sum = add(sum, t.search(r));
    r.lastIndex = 0; sum = add(sum, t.match(r)); r.lastIndex = at; if (r.global) sum = add(sum, [...t.matchAll(r)].map(x => x.index + ":" + x[0]));
  }
  console.log(hundred, fit, sum);
}
