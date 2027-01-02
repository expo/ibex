// JSON, regular expressions that split, and functions with far too much in them.
const show = (x) => console.log(x);
const sym = Symbol("s"), f = () => 1;
class P { constructor(x) { this.x = x; this["a\"b\\c"] = 1; this.é = "ü\n\u2028\ud800"; } }
const ranked = (n) => { const o = {}; if (n & 1) o.b = 1; if (n & 2) o.a = { inner: n, u: undefined }; if (n & 4) o["0"] = [n, , "x"]; o.last = n; return o; };
for (let i = 0; i < 8; i++) show(JSON.stringify(ranked(i)));
show(JSON.stringify({ a: undefined, b: f, c: sym, d: null, e: NaN, f: -0, g: 1e21, h: true, i: false, j: "", k: [undefined, f, sym, null, NaN], [sym]: 1 }));
show(JSON.stringify([new P(1), new P(undefined), new P([])])); show(JSON.stringify([])); show(JSON.stringify({}));
const dict = {}; for (const k of ["z", "1", "y y", "\"q\"", "é"]) dict[k] = k.length > 1 ? k : undefined; dict.n = 5; show(JSON.stringify(dict));
show(JSON.stringify([new Map([[1, 2]]), new Set([1]), new Uint8Array([1, 2]).length, [[[]]], [{}], new Error("no")]));
show(JSON.stringify("text \u0007 é 😀")); show(JSON.stringify(undefined)); show(JSON.stringify(f)); show(JSON.stringify(null)); show(JSON.stringify(1 / 3));
const round = { name: "r" }; round.self = round; try { JSON.stringify(round); } catch (e) { show(e.constructor.name); }
let deep = []; for (let i = 0; i < 700; i++) deep = [deep, { i }]; show(JSON.stringify(deep).length);
const tries = ["a, b,c ,  d", "", ",", "1-2--3", "a1b22c333", "über,Öl;x", "a😀b😀😀c", "one\ntwo\r\nthree"];
for (const t of tries) show([t.split(/,/), t.split(/\s*,\s*/), t.split(/-+/), t.split(/[0-9]+/), t.split(/[^a-z]/), t.split(/\r?\n/), t.split(/😀/u), t.split(/\p{P}/u), t.split(/[à-ý]/), t.split(/x*/)].map((l) => l.join("|") + l.length).join(" ; "));
show(JSON.stringify([1, 2].map((x) => ({ x, y: x > 1 ? "two" : undefined }))));
