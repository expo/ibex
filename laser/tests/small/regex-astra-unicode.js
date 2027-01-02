const show = value=>console.log(JSON.stringify(value));
for (const [name,flags] of [
  ["\\p{Script=Greek}","u"], ["\\p{Script_Extensions=Hira}","v"],
  ["\\p{scx=Grek}","u"], ["\\p{gc=digit}","v"], ["\\p{Combining_Mark}","v"],
  ["\\p{RGI_Emoji}","v"], ["\\p{Basic_Emoji}","v"], ["\\p{RGI_Emoji_Flag_Sequence}","v"],
  ["\\p{RGI_Emoji}","u"], ["\\P{RGI_Emoji}","v"], ["[^\\p{Basic_Emoji}]","v"],
  ["\\p{NFC_Inert}","v"], ["\\p{Lower_Case_Letter}","u"], ["\\p{Greek}","u"],
  ["\\p{sc=Hrkt}","v"], ["\\p{Script=greek}","u"], ["[\\p{lu}]","u"],
  ["\\p{Emoji=Yes}","v"], ["\\p{\\}","u"], ["(?-:a)","i"], ["(?i--m:a)",""],
  ["[\\8]","v"], ["(?i-i:a)",""], ["(?i-:a)","v"]
]) {
  try {show([name,flags, "A1αβーあ👩‍👩‍👧🇺🇸😁#️⃣α\u0301".match(new RegExp(name,flags+"g"))])}
  catch(e){show(e.message)}
}
show(/(𐐀)\1/iu.exec("𐐀𐐨"));
show(/.*😀/u.exec("x😀x"));
show(/(?<=ü)/gu.exec("😀ü😀").index);
show(new RegExp("(?=".repeat(90)+"a"+")".repeat(90)).exec("za").index);
for (const [src,t] of [
  ["(a+)b\\1","aaabaa"], ["([ab]+)c\\1","abbcbb"], ["(a){0}b+","bb"], ["(?<=x)","xxx"],
  ["(?:(?<=x)y*)","xxyz"], ["(.+)X\\1","zABXAB"], ["(?<=ab)(?=ab)","abab"],
  ["(?<=😀)[^x]","😀😀xy"], ["[a-z]+\\d","a b aaa 123 ab3"],
  ["(?:a*?b|(?<x>aa)+){40,45}","b".repeat(41)],["(?:a{0}){30000}c","cc"]
]){
  const re = new RegExp(src,"dgu");
  show(Array.from(t.matchAll(re), m=>[m[0],m.indices,m.groups]));
}
