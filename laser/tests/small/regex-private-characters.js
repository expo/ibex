// Private characters have no property but that. macOS counts some of them, its own symbols, as letters, marks and signs.
const own = c => c >= 0xe000 && c <= 0xf8ff || c >= 0xf0000 && (c & 0xffff) < 0xfffe;
const names = ["Alphabetic", "Any", "Assigned", "ASCII", "Case_Ignorable", "Emoji", "Grapheme_Base", "Grapheme_Extend", "ID_Continue", "Math", "White_Space", "C", "Cn", "Co", "L", "Lm", "Lo", "M", "Mn", "N", "Nl", "No", "P", "Pd", "Pe", "Po", "Ps", "S", "Sc", "Sm", "So",
  "sc=Common", "sc=Unknown", "sc=Zzzz", "scx=Common", "scx=Unknown", "scx=Latin"];
const all = []; for (let c = 0xe000; c < 0x110000; c++) if (own(c) && (c < 0xf900 || c % 7 === 0 || (c & 0xffff) > 0xff00 || (c & 0xffff) < 0x2000)) all.push(String.fromCodePoint(c));
for (const p of names) {
  const yes = new RegExp(`^\\p{${p}}$`, "u"), no = new RegExp(`^\\P{${p}}$`, "u"); let n = 0, both = 0;
  for (const s of all) { const x = yes.test(s); if (x) n++; if (x === no.test(s)) both++; }
  console.log(p, n, all.length, both);
}
console.log(/^\p{RGI_Emoji}$/v.test("👨‍👩‍👧"), /^[\p{L}--\p{Lu}]$/v.test("\uf8ff"), /\p{L}/u.test("\uf8ff"), "\uf8ff".toUpperCase() === "\uf8ff");
