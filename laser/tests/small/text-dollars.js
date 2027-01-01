// `$` in every position of what is put in, for a text and for a regular expression, with and without groups and names.
const bits = ["$", "$$", "$&", "$`", "$'", "$1", "$0", "$01", "$10", "$11", "$2", "$<n>", "$<", "$<x>", "$<n", ">", "a", "", "$a", "é", "Ω", "$12", "$99", "$00", "$$1", "1"];
let sum = 0, k = 0; const add = (t) => { let q = ""; for (let i = 0; i < t.length; i++) { sum = Math.imul(sum ^ t.charCodeAt(i), 16777619) >>> 0; q += t[i]; } sum = Math.imul(sum ^ t.length, 16777619) >>> 0; if (q !== t) console.log("not the same text", t); };
const texts = ["xaby", "abab", "éabΩ", "ab", "zz", "Ωab"], res = [/ab/, /(a)(b)/, /(a)(b)/g, /(?<n>a)b/g, /(a)()()()()()()()()()(b)/, /(a)|(b)/g, /(?<n>b)|a/g, /(?:)/g];
for (const a of bits) {
  for (const b of bits) for (const w of [a + b, "-" + a + b + "+", a + "." + b]) {
    for (const t of texts) { add(t.replace("ab", w)); add(t.replaceAll("ab", w)); add(t.replaceAll("b", w)); if (k++ % 7 === 0) add(t.replaceAll("", w)); for (const e of res) add(t.replace(e, w)); }
  }
  console.log(JSON.stringify(a), sum, JSON.stringify("1ab2ab3".replaceAll("ab", "[" + a + "]")), JSON.stringify("1ab2ab3".replace(/(?<n>a)(b)/g, "[" + a + "]")));
}
