// Random expressions and texts, from a seed. The same program runs in Node and here, so all that differs shows. SUMS has what Node says for each hundred
// of them: if one of those is different, the cases in it are printed, and otherwise nothing but one line at the end.
// SLOW has the numbers of those that need so many steps that Node takes long for them, too: they are left out.
// What Node does in another way than the standard isn't made at all, see `odd`.
const SEED = 11, HUNDREDS = 50, SUMS = [2589236644,3088157099,4120122398,1233426686,311215946,4060721460,3122809169,1196378174,1013363574,4023405377,2183758121,3054850090,2284307134,2397395791,3208092581,1929237913,3847710336,747586208,2741835808,1383173425,2877658070,1148659874,700024481,3502639917,2726942194,2524439187,3958726692,3663331673,1399060885,1689368478,2719486866,2365317940,188012241,3453648880,505831004,2420243956,917812933,2904593402,3184846030,2876143920,3652166625,2344586554,2166325062,2626759732,350173750,2450559864,2854441646,1969222733,152613076,4228930703], SLOW = [2579, 2673];
let state = SEED * 7919 >>> 0;
const rnd = n => { state = Math.imul(state ^ state >>> 15, 0x2c1b3c6d) + 0x9e3779b9 >>> 0; let x = state; x = Math.imul(x ^ x >>> 12, 0x297a2d39) >>> 0; return ((x ^ x >>> 15) >>> 0) % n; };
const pick = l => l[rnd(l.length)];
const CHARS = ["a", "b", "c", "A", "B", "k", "K", "s", "S", "0", "1", "_", " ", "-", "\n", "x", "y", "z", "é", "É", "ß", "ſ", "K", "σ", "ς", "Σ", "µ", "μ", "ÿ", "Ÿ", "я", "Я", "\u2028", "\u00a0", "😀", "𐐀", "𐐨", "\ud83d", "\udc00", "ı", "İ", "i", "I", "ǆ", "ǅ", "ᾳ", "ᾼ", "."];
const PLAIN = ["a", "a", "a", "b", "b", "c", "A", "B", "1", " ", "_", "-", "x"];
let flags, names, groups, depth, wild;
const char = () => wild ? pick(CHARS) : pick(PLAIN);
const lit = () => { const c = char(); return /[\\^$.*+?()[\]{}|\/]/.test(c) ? "\\" + c : c === "\n" ? "\\n" : c === "-" && wild && rnd(2) ? "\\x2d" : c; };
const PROPS = ["\\p{L}", "\\P{L}", "\\p{Lu}", "\\p{Ll}", "\\P{Lu}", "\\p{Script=Greek}", "\\p{sc=Cyrillic}", "\\p{Any}", "\\p{ASCII}", "\\P{ASCII}", "\\p{Alphabetic}", "\\p{White_Space}", "\\p{Emoji_Presentation}", "\\p{N}", "\\p{General_Category=Decimal_Number}", "\\p{Uppercase}", "\\P{Lowercase}"];
const KINDS = ["\\d", "\\D", "\\w", "\\W", "\\s", "\\S"];
const inClass = () => { const k = rnd(12); if (k < 7) return pick(PLAIN.filter(x => x !== "-")) + (rnd(4) ? "" : "-" + pick(["b", "c", "x", "z", "é", "я"])); if (k < 9) return pick(KINDS); if (k < 10 && /[uv]/.test(flags)) return pick(PROPS); if (k < 11) return pick(["\\n", "\\t", "\\b", "\\u0041", "\\x61", "\\-", "\\]", "\\\\", "0-9", "a-z", "A-Z", "\\u{1F600}", "\\cA", "\\u00e9-\\u00ff"]); return lit(); };
const classV = d => {
  const operand = () => { const k = rnd(8); if (d > 0 && k < 3) return classV(d - 1); if (k < 4) return pick(KINDS); if (k < 5) return pick(PROPS); if (k < 6) return "\\q{" + Array.from({ length: 1 + rnd(3) }, () => Array.from({ length: rnd(4) }, () => pick(["a", "b", "c", "A", "😀"])).join("")).join("|") + "}"; return pick(["a", "b", "c", "x", "é", "\\-", "😀"]); };
  const op = rnd(4), n = 1 + rnd(3); let s = "[" + (rnd(5) ? "" : "^");
  if (op === 0) return s + Array.from({ length: n + 1 }, operand).join("--") + "]"; if (op === 1) return s + Array.from({ length: n + 1 }, operand).join("&&") + "]";
  return s + Array.from({ length: n }, () => rnd(4) ? operand() : pick(["a-c", "0-9", "A-Z", "a-z"])).join("") + "]";
};
const cls = () => flags.includes("v") ? classV(2) : "[" + (rnd(3) ? "" : "^") + Array.from({ length: rnd(4) + (rnd(20) ? 1 : 0) }, inClass).join("") + "]";
const quant = () => pick(["*", "+", "?", "*", "+", "{2}", "{1,2}", "{0,1}", "{2,}", "{0,3}", "{1,}", "{0}", "{3,4}"]) + (rnd(3) ? "" : "?");
function atom() {
  const k = rnd(30);
  if (k < 12 || depth <= 0) return lit(); if (k < 15) return cls(); if (k < 17) return pick(KINDS); if (k < 18) return ".";
  if (k < 19 && /[uv]/.test(flags)) return pick(PROPS);
  if (k < 20) return groups ? "\\" + (1 + rnd(groups + (rnd(9) ? 0 : 1))) : lit(); if (k < 21) return names.length ? "\\k<" + pick(names) + ">" : lit();
  depth--; let r;
  if (k < 25) { groups++; r = "(" + either() + ")"; } else if (k < 26) { groups++; const n = pick(["n", "m", "$x", "é"]); if (names.includes(n)) { r = "(" + either() + ")"; } else { names.push(n); r = "(?<" + n + ">" + either() + ")"; } }
  else if (k < 28) r = "(?:" + either() + ")"; else if (k < 29) r = pick(["(?=", "(?!", "(?<=", "(?<!"]) + either() + ")"; else r = pick(["(?i:", "(?-i:", "(?s:", "(?m:", "(?im-s:", "(?-m:"]) + either() + ")";
  depth++; return r;
}
const piece = () => { const k = rnd(24); if (k < 1) return "^"; if (k < 2) return "$"; if (k < 3) return "\\b"; if (k < 4) return "\\B"; const a = atom(); return rnd(5) < 2 && !/^\(\?(=|!|<=|<!)/.test(a) ? a + quant() : a; };
const row = () => Array.from({ length: rnd(4) + (rnd(8) ? 1 : 0) }, piece).join("");
const either = () => { let s = row(); while (!rnd(4)) s += "|" + row(); return s; };
const ODD = ["(", ")", "[", "]", "{", "}", "*", "+", "?", "\\", "(?", "(?<", "{2,1}", "a{", "{1", "\\u", "\\x", "\\u{", "\\c", "\\8", "\\00", "\\07", "\\101", "[b-a]", "[\\d-z]", "[a-\\w]", "(?<n>", "\\k<n>", "\\k", "(?i-i:a)", "(?-:a)", "(?ii:a)", "\\p{X}", "\\p", "--", "&&", "|", "\\/", "/", "(?a:b)", "\\-", "(?<1a>b)", "\\u{110000}", "\\ud83d\\ude00", "(?<=a)*", "(?=a)*", "\\_", "\\a", "a**", "[", "[^]", "[]"];
const show = x => JSON.stringify(x, (k, v) => v === undefined ? "?u" : v instanceof Map ? [...v] : v);
const whole = r => r && [r.index, [...r], r.groups && Object.entries(r.groups).map(([k, v]) => [k, v === undefined ? "?u" : v]), r.indices && [[...r.indices], r.indices.groups && Object.entries(r.indices.groups)], r.length];
// V8 forgets `i` for sets in and behind groups like (?i:…), tries \b, \B and what looks around also between the two halves of a character, where it can go on
// for ever, and says that ſ, which only differs from s in case, isn't in \p{ASCII}, and A not in [\q{A}], with the flags iv.
const odd = (source, flags, text) => /\(\?-?i/.test(source) && /\[|\\[a-zA-Z]/.test(source) || /[uv]/.test(flags) && /\\[bB]|\(\?<?[!=]/.test(source) && /[\ud800-\udfff]/.test(text) || flags.includes("i") && flags.includes("v") && /ASCII|\\q/.test(source);
function make() {
  wild = rnd(3) === 0; flags = ["", "", "g", "g", "i", "y", "u", "m", "s"][rnd(9)]; for (const c of "gimsyd") if (!rnd(7) && !flags.includes(c)) flags += c; if (!rnd(5) && !flags.includes("u")) flags += rnd(2) ? "u" : "v";
  names = []; groups = 0; depth = 3; let source = either(); if (!rnd(30)) source = "(?<d>" + source + ")|(?<d>a|" + lit() + ")" + either(); if (!rnd(12)) { const at = rnd(source.length + 1); source = source.slice(0, at) + pick(ODD) + source.slice(at); }
  let text = ""; const n = rnd(16); const own = [...source].filter(c => !/[\\^$.*+?()[\]{}|<>=!:,]/.test(c)); for (let i = 0; i < n; i++) text += own.length && rnd(5) < 3 ? pick(own) : char(); if (!rnd(6)) text = text.repeat(4).slice(0, 22);
  return [source, text];
}
let number = 0;
function one() {
  number++; state = Math.imul(SEED, 7919) + Math.imul(number, 104729) >>> 0; if (SLOW.includes(number)) return ["slow"];
  let source, text; do { [source, text] = make(); } while (odd(source, flags, text));
  let out = [];
  try {
    const re = new RegExp(source, flags); if (!rnd(9)) re.exec = function (s) { return RegExp.prototype.exec.call(this, s); }; // the way of the standard, step by step
    if (!rnd(3)) re.lastIndex = rnd(5); out.push(whole(re.exec(text)), re.lastIndex, re.source, re.flags);
    const at = re.lastIndex; out.push(re.test(text), re.lastIndex); re.lastIndex = at; out.push(text.search(re), re.lastIndex);
    out.push(text.split(re), text.split(re, rnd(4)), re.lastIndex); out.push(text.replace(re, "[$&|$1|$2$10|$`|$'|$$|$<n>|$<é]"), re.lastIndex, text.replace(re, "-"), text.replace(re, "é$01я"));
    out.push(text.replace(re, (...a) => "<" + a.map(x => x === undefined ? "?" : typeof x === "object" ? show(Object.entries(x)) : x).join(";") + ">"), re.lastIndex);
    const m = text.match(re); out.push(m && [...m], re.lastIndex); if (re.global) { out.push([...text.matchAll(re)].map(whole)); out.push(text.replaceAll(re, "$&$&")); }
  } catch (e) { out.push(e.name + (/v/.test(flags) || /\(\?<([^>]*)>.*\(\?<\1>/.test(source) ? "" : ": " + e.message)); } // with two mistakes in it, another one can be told
  return [source, flags, text, out];
}
const hash = s => { let h = 0x811c9dc5; for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 0x01000193) >>> 0; return h; };
let bad = 0, all = 0;
for (let h = 0; h < HUNDREDS; h++) {
  const cases = []; let sum = 0; for (let i = 0; i < 100; i++) { const c = show(one()); cases.push(c); sum = Math.imul(sum, 31) + hash(c) >>> 0; }
  all = all * 31 + sum >>> 0; if (typeof WANT === "undefined" && sum !== SUMS[h]) { bad++; if (bad < 4) { console.log("hundred", h, "is", sum); cases.forEach((c, i) => console.log(h * 100 + i, c)); } }
  if (typeof WANT !== "undefined") WANT.push(sum);
}
console.log(HUNDREDS, "hundreds,", bad, "differ, sum", all);
