// Text from several + in a row, with pieces that change, throw or are looked at in between.
const out = [];
const o = { get a() { out.push("get a"); return "A"; }, b: "b", n: 1.5, z: -0, t: { toString() { out.push("to text"); return "T"; } } };
class R { constructor(i) { this.sku = "s" + i; this.name = "näme" + i; this.wide = "\u4e2d" + i; this.price = i * 1.25; this.gone = i % 2 ? undefined : null; } get late() { out.push("late" + this.sku); return this.sku + "!" + this.price; } bad() { throw new Error("x" + this.sku + ":" + this.price); } }
function row(r) { return "<li>" + r.sku + ": " + r.name + " ($" + r.price.toFixed(2) + ")" + r.price + "|" + r.gone + "</li>"; }
function wide(r, s) { return s + r.wide + s + r.sku + 1 + 2 + (1 + 2) + true + "é" + s; }
function late(r) { return "a" + r.sku + r.late + "b" + r.sku + r.late + "c"; }
function page(l) { let h = "<ul>"; for (const r of l) { if (r.price > 1) h += "<li>" + r.sku + ": " + r.name + ` (${r.price + "x" + r.sku})` + "</li>"; else h += "-" + r.sku; } return h + "</ul>" + l.length + "."; }
function self(n) { let s = "ab"; let t = ""; for (let i = 0; i < n; i++) { t = s + i + (s += "c" + i) + s; } return t + "/" + s; }
function swap(n) { let a = "a", b = "b"; for (let i = 0; i < n; i++) { const c = a + "," + b + i; a = b; b = c.length > 60 ? "z" : c; } return a + "#" + b; }
function tries(r) { let s = "s"; try { s = "p" + r.sku + r.bad() + "q"; } catch (e) { s = s + e.message + "!" + r.sku; } return s; }
function cell(l) { let s = ""; l.forEach((r, i) => { s += "<" + r.sku + i + ">"; }); const f = () => s + "." + s + "."; s += "x" + l.length; return f() + s; }
function objects() { return "1" + o.a + o.b + o.n + o.z + o.t + o.b + "2"; }
function numbers(a, b) { return a + b + "x" + a + b + -b + a * 1e21; }
async function waits(r) { return "w" + r.sku + await r.name + "v" + r.sku + (await null) + "u"; }
const l = []; for (let i = 0; i < 12; i++) l.push(new R(i));
let h = 0; const mix = (s) => { for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) | 0; return s; };
for (let k = 0; k < 3; k++) {
  for (const r of l) { mix(row(r)); mix(wide(r, "-")); mix(wide(r, "\u4e00")); mix(late(r)); mix(tries(r)); mix(await waits(r)); }
  out.push(row(l[3]), wide(l[2], "_"), late(l[1]), page(l).length, mix(page(l)).slice(0, 60), self(4), mix(self(40)).length, swap(9), tries(l[5]), cell(l), objects(), numbers(1, 2.5), await waits(l[4]));
}
let big = ""; for (let i = 0; i < 3000; i++) { big += "k" + i + ":" + (i % 7) + ";"; if (i % 500 === 0) out.push(big.length); }
mix(big); console.log(h, out.join("\n"));
