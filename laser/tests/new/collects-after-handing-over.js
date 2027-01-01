// flags: --max-heap-mb=64
// The interpreter does one operation of a function and then has to do all the rest of it. That can take long, and the
// memory that it goes through has to come back.
const out = [];
const text = { t: "" }, other = { t: "ä".repeat(280) };
out.push(text.t.length, text.t.codePointAt(700), other.t.lastIndexOf("字"));
const g = { t: "" };
for (let i = 0; i < 20000; i++) { g.t += "row " + "\n"; }
let n = 0; for (let i = 0; i < 300000; i++) { const l = [i, "x" + i]; n += l[1].length; }
console.log(g.t.length, n, out.join());
function inner(o) {
  const c = o.t.codePointAt(5); let s = 0;
  for (let i = 0; i < 300000; i++) { const l = [i, c, "x" + i]; s += l.length + l[2].length; }
  return s;
}
console.log(inner({ t: "abcdefgh" }), inner({ t: "" }), inner(text));
