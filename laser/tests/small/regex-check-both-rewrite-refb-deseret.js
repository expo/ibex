// In compiled mode (re_write.h), R_REFB (lookbehind backreference) fails to match non-BMP case-folded characters under /iu.
const r = /(?<=\1(𐐀))a/iu;
console.log(r.exec("𐐨𐐀a")?.index, r.exec("𐐀𐐨a")?.index, r.exec("𐐀𐐀a")?.index);
const r2 = /(𐐀)\1/iu;
console.log(r2.exec("𐐀𐐨")?.index, r2.exec("𐐨𐐀")?.index);
