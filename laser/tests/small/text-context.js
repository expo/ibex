// Unicode 18
let out = [];
for (let cp = 0x1df00; cp <= 0x1dfff; ++cp) {
  let c = String.fromCodePoint(cp);
  out.push((c + "Σ").toLowerCase().endsWith("ς") ? 1 : ("A" + c + "Σ").toLowerCase().endsWith("ς") ? 2 : 0);
}
console.log(out.join(""));
for (let c of ["\u0277", "\ua7dd", "\uab6c", "\u{1df40}", "\u{1df41}", "\u{1df95}"]) {
  console.log((c + "Σ").toLowerCase(), ("İΣ" + c).toLowerCase(), c.toUpperCase(), c.normalize("NFKC"));
}
