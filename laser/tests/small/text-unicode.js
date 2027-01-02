// Unicode 18
// All 0x110000 code points, including unpaired surrogates. The bar stops
// context, combining sequences and surrogate pairs crossing a boundary.
const forms = ["NFC", "NFD", "NFKC", "NFKD"];
let hash = 17, bad = 0, input = "";
function check(label, s, twice, base) {
  if (twice !== s && bad++ < 5) console.log("not idempotent", label, base);
  // Equality checks every unit of unchanged chunks in one operation.
  // Only a changed chunk needs a per-unit JS loop to fingerprint it.
  if (s === input) { hash = Math.imul(hash ^ base ^ s.length, 31); return; }
  let h = hash;
  for (let i = 0; i < s.length; ++i) h = (Math.imul(h, 31) + s.charCodeAt(i)) | 0;
  hash = (h ^ s.length) | 0;
}
let codes = [], hashes = [];
for (let base = 0; base < 0x110000; base += 2048) {
  codes.length = 0;
  for (let j = 0; j < 2048; ++j) codes.push(base + j, 124);
  let s = String.fromCodePoint.apply(null, codes);
  input = s;
  let a = s.toLowerCase(), b = s.toUpperCase();
  check("lower", a, a.toLowerCase(), base);
  check("upper", b, b.toUpperCase(), base);
  for (let j = 0; j < 4; j++) {
    let f = forms[j], t = s.normalize(f);
    check(f, t, t.normalize(f), base);
  }
  if ((base & 65535) === 63488) { hashes.push(hash); hash = 17; }
}
console.log("planes", hashes.join(","), "errors", bad);
// Force ICU's variable-length retry, both on stack and off.
for (let n of [40, 600]) console.log("\ufdfa".repeat(n).normalize("NFKD").length);
for (let s of ["\u0391\u0300\u03a3", "Straße", "A\u0301", "\u00ff\u00df\u00b5", "\u0130", "\u212b"]) {
  console.log(s.toUpperCase(), s.toLowerCase(), s.normalize("NFC"), s.normalize("NFKD"));
}
