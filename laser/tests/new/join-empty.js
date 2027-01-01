// A text joined with an empty one must be a text of its own before it grows in place.
const n = process.argv.length > 100 ? 5 : 2, e = n > 2 ? "x" : "", out = [];
const make = (k) => { let s = ""; for (let i = 0; i < k; i++) s += String.fromCharCode(97 + (i + n) % 26); return s; };
for (const k of [1, 5, 9, 20, 40, 100, 1000]) {
  const base = make(k), keep = base.slice(0) + "|";
  let a = base + e; for (let i = 0; i < 50; i++) a += "Z";
  let b = e + base; for (let i = 0; i < 50; i++) b += "Y";
  let c = `${e}${base}`; c += "1"; c += "22"; c += "333";
  let d = e; d += base; for (let i = 0; i < 9; i++) d += "Q";
  let f = base; f += e; for (let i = 0; i < 9; i++) f += "R";
  let g = [base, e].join(""); g += "S"; g += "T";
  let h = `${e}${base}${e}`; h += "U"; h += "V";
  out.push([k, base.length, base + "|" === keep, a.length, b.length, c.length, d.length, f.length, g.length, h.length, a.slice(k, k + 3), b.slice(k, k + 3), c.slice(k), d.slice(k), f.slice(k), g.slice(k), h.slice(k)].join(" "));
}
console.log(out.join("\n"));
