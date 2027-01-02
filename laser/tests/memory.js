// Memory: garbage of every kind while something alive is held in every kind of place.
class List { constructor() { this.head = null; this.n = 0; } push(v) { this.head = { v, next: this.head }; this.n++; return this; } sum() { let s = 0; for (let p = this.head; p; p = p.next) s += p.v.x; return s; } }
class Pt { constructor(x, y) { this.x = x; this.y = y; this.name = "p" + x; } add(o) { return new Pt(this.x + o.x, this.y + o.y); } }
let globalKeep = null;
function churn(n) { let last = ""; for (let i = 0; i < n; i++) { const a = [i, i + 1, i + 2]; const o = { a, s: "str" + i }; last = o.s + a.length; } return last; }
function build(depth) { if (depth === 0) return { l: null, r: null, tag: "leaf" + churn(1) }; const l = build(depth - 1); const r = build(depth - 1); return { l, r, tag: "n" + depth }; }
function count(t) { return t ? 1 + count(t.l) + count(t.r) + (t.tag.length > 100 ? 1 : 0) : 0; }
const keep = new List(); for (let i = 0; i < 200; i++) { keep.push(new Pt(i, i * 0.5)); churn(5); } console.log(keep.sum(), keep.n, keep.head.v.name);
globalKeep = build(6); churn(300); console.log(count(globalKeep), globalKeep.l.r.tag);
const mapped = [1, 2, 3, 4, 5].map((x) => { churn(20); return { k: "k" + x, v: [x, x * 2] }; }); console.log(mapped.map((m) => m.k + m.v.join("/")).join(" "));
const kept = mapped.filter((m) => { churn(10); return m.v[0] % 2; }); churn(50); console.log(kept.length, kept[2].k);
console.log(["a", "b", "c", "d"].reduce((acc, x) => { churn(10); return { s: acc.s + x, prev: acc }; }, { s: "", prev: null }).prev.s);
const cells = []; for (let i = 0; i < 20; i++) { let n = "c" + i; const inc = () => { n = n + "."; churn(3); return n; }; cells.push(inc); inc(); } churn(100); console.log(cells[7](), cells[19](), cells[7]());
const views = []; for (let i = 0; i < 20; i++) { const big = new Float64Array(100); big[50] = i; views.push(big.subarray(50, 52)); churn(5); } churn(100); console.log(views.map((v) => v[0] + v.length).join());
const grown = []; for (let i = 0; i < 500; i++) { grown.push("g" + i); if (i % 50 === 0) churn(20); } let len = 0; for (const g of grown) len += g.length; console.log(len, grown[250], grown[499]);
let p = new Pt(0, 0); for (let i = 0; i < 100; i++) { p = p.add(new Pt(1, 2)); churn(2); } console.log(p.x, p.y, p.name);
const sorted = Array.from({ length: 60 }, (_, i) => ({ k: (i * 37) % 60, s: "s" + i })).sort((a, b) => { churn(1); return a.k - b.k; }); churn(50); console.log(sorted[0].s, sorted[30].s, sorted[59].s);
function chain(n, prev) { const me = { n, prev }; if (n === 0) return me; churn(2); const r = chain(n - 1, me); return { n: r.n + me.n, prev: r }; } console.log(chain(50, null).n);
const mix = [1, "two" + churn(1), null, [3, "x" + churn(1)], { q: "deep" + churn(1) }]; churn(100); console.log(mix[1], mix[3].length, mix[4].q);
let s = ""; for (let i = 0; i < 300; i++) { s += i; if (s.length > 200) s = s.slice(100); } console.log(s.length, s);
console.log(JSON.stringify({ kept, list: grown.slice(0, 3) }));
