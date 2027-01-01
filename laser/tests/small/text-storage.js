// Long results should lose their wide representation when the last wide
// unit is removed. Compare by value and use the result as an object key.
function same(got, expected) {
  let dict = {};
  dict[got] = 47;
  if (got !== expected || dict[expected] !== 47) throw new Error("width or contents " + got.length);
}
const white = "\t\n\v\f\r \u00a0\u1680\u2000\u2001\u2002\u2003\u2004\u2005\u2006\u2007\u2008\u2009\u200a\u2028\u2029\u202f\u205f\u3000\ufeff";
const keep = "\0\u0085\u180e\u200b\u2060";
same((white + keep + white).trim(), keep);
same(white.trimStart(), "");
same((white+"café").trimLeft(), "café");
same(("café"+white).trimRight(), "café");
for (let size of [0,1,2,3,4,7,8,9,15,16,17,31,32,33,63,64,65,255,256,257,4092,4093,8184,8185,8192,12003]) {
  let x = "è".repeat(size), y = "Δ".repeat(size);
  same((x + "Ω" + x).replace("Ω", ""), x + x);
  same(("Ω" + x + "Ω").replaceAll("Ω", "$$"), "$" + x + "$");
  same(("Ω" + x).slice(1), x);
  same(x.padEnd(size + 2, "abΩ"), x + "ab");
  same(x.padStart(size + 1, "ÿΩ"), "ÿ" + x);
  same(y.padEnd(size + 5, "Åä"), y + "ÅäÅäÅ");
  same("x".padStart(1 + size, x + "Ω"), x + "x");
  same(y.concat("!","?",x, ""), y+"!?"+x);
  same(x.replaceAll("è", "$&x"), "èx".repeat(size));
  same(x.replaceAll("", "Ω"), "Ω" + "èΩ".repeat(size));
  same(y.toLowerCase(), "δ".repeat(size));
  same(x.toUpperCase(), "È".repeat(size));
  same(("İ".repeat(size)).toLowerCase(), "i\u0307".repeat(size));
  same(("e\u0301".repeat(size)).normalize(), "é".repeat(size));
  same(("x".repeat(size) + "\udc11\ud911😀\ud911").toWellFormed(),
       "x".repeat(size) + "\ufffd\ufffd😀\ufffd");
}
for (let s of ["a", "\u00ff", "Ω", "\ud900", "\udfff", "😀", "😀\ud800\ud801\udc00", "\ud800\udfff\udfff"]) {
  let t = String.fromCodePoint(...Array.from(s, c => c.codePointAt(0)));
  same(s, t);
  console.log(s.length, s.isWellFormed(), s.toWellFormed().isWellFormed(),
    JSON.stringify([...Object(s)]), JSON.stringify(s.split("", -1)));
}
let bytes = "";
for (let i = 0; i < 256; i++) bytes += String.fromCharCode(i);
console.log(bytes.toUpperCase().length, bytes.toLowerCase().length,
            bytes.normalize("NFKC").length, bytes.normalize("NFKD").length);
console.log("storage ok");
