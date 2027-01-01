// An argument that is a text in practice, although the program could hand in something else.
function esc(e) { if (e.length === 0) return e; let o = ""; for (let i = 0; i < e.length; i++) { const c = e.charCodeAt(i); o += c === 38 ? "&amp;" : e[i]; } return o; }
function out(e) { const w = typeof e; return w === "number" ? "" + e : w === "string" ? esc(e) : w === "object" && e ? kids(e) : esc("" + e); }
function kids(l) { let s = ""; for (const x of l) s += out(x); return s; }
function add(a, b) { return a + b; }
let t = 0;
for (let k = 0; k < 2000; k++) { t += kids(["a & b", k, "x" + k, ["in", 5, [true, "&"]]]).length; t += add("a", "b" + k).length; }
console.log(t, kids(["q", 1.5, null, undefined, { [Symbol.iterator]: function* () { yield "gen & "; yield 7; } }]));
for (const v of [[38, 1], ["&", "b"], { length: 2, charCodeAt: () => 38, 0: "x", 1: "y" }]) { try { console.log(esc(v)); } catch (e) { console.log(e instanceof TypeError); } }
console.log(add(1, 2), add("a", 2), add([1], {}), esc(""), esc([]).length);
