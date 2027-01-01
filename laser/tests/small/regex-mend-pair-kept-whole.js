// With u and v, a match neither starts nor ends between the two halves of a character, whatever finds the place.
const texts = ["\ud801x\ud801\udc00", "\udc00\ud801\udc00x", "x\ud83d\ude00", "\ude00\ud83d\ude00\ude00", "a\ud83d\ude00\ude00b", "\ud83d\ud83d\ude00\ud83d", "\ud83d\ude00\ud83d\ude00"];
const all = [
  /(\ud801)x\1/u, /(\ud801)x\1/iv, /(\ud801)x\1?/u, /(\ud83d)\1/u, /(\ud83d)\1/v, /(\ud83d)\1$/iu, /(?<=\1(\ude00))/u, /(?<=\1(\ude00))/iv, /(\ude00).*(?<=\1)/u, /(?<h>\ude00).*(?<=\k<h>)\k<h>/v, /(?<h>\ud83d\ude00)\k<h>/u, /(\ud83d)\1/, /(\ude00).*(?<=\1)/i,
  /(?<!a)\ude00/u, /(?<!a)\ude00/v, /\B\ude00/u, /(?<=😀)\ude00/u, /(?<!a)[\ude00b]/iu, /(?<!a)\ude00/, /(?<=\ude00)[^]/u, /(?<=\ud83d)[^]/u, /(?<=[\ud83d\u{1f600}])\ude00/v,
];
const show = (m) => m && [m.index, ...m].map((x) => typeof x == "string" ? [...x].map((c) => c.codePointAt(0).toString(16)).join("+") : x).join(" ");
for (const r of all) {
  const made = new RegExp(r.source, r.flags + "g");
  console.log(String(r).replace(/[\ud800-\udfff]/g, (c) => c.charCodeAt(0).toString(16)), texts.map((t) => show(r.exec(t)) + " | " + [...t.matchAll(made)].map(show)).join(" ; "));
}
