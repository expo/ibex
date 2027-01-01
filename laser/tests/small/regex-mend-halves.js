// A back-reference with the flags iu compares whole characters: 𐐀 and 𐐨 only differ in case, and their halves say nothing about that.
console.log(/(𐐀)\1/iu.test("𐐀𐐨"), /(?<x>𐐀|a)\k<x>$/iv.exec("aA𐐨𐐀")?.index, /(?<=\1(𐐀))$/iu.test("𐐨𐐀"), /(𐐀)\1/u.test("𐐀𐐨"), /(?i:(𐐀)\1)/u.test("𐐀𐐨"));
