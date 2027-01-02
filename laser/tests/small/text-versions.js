// Case and decomposition differences between versions of Unicode.
let out = [];
for (let c of [0x1c89,0x1c8a,0xa7cb,0xa7cc,0xa7ce,0xa7cf,0xa7d2,0xa7d4,0xa7da,0xa7dc,0x264,0x19b,0x10d50,0x16ea0,0x105c9,0x1ccf0,0x1ccd6,0x1e030]) {
  let s = String.fromCodePoint(c);
  let a = s.toLowerCase(), b = s.toUpperCase(), d = s.normalize("NFKD");
  if (a !== b || s !== d) out.push([c,a.codePointAt(0),b.codePointAt(0),d.codePointAt(0)]);
}
console.log(JSON.stringify(out));
