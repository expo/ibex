var odd = 1 < 2;

function node(t, i) { return { type: t, start: i, end: 0, loc: null }; }
function Node3(p, i) { this.type = ""; this.start = i; this.end = 0; if (p.locs) this.loc = { line: 1, col: i }; }
Node3.prototype.finish = function (t, e) { this.type = t; this.end = e; return this; };
Node3.prototype.extra = function (k, x) { this[k] = x; return this; };
Node3.prototype.param = function (x) { this.param = x; this.kind = "param"; return this; };
function parse(o, i) { const n = new Node3(o, i), m = node("lit", i); if (o.odd) { n.callee = m; n.args = [m, n.start]; m.raw = "raw" + i; if (i % 2) { m.computed = true; n.raw = i; } } if (o.first) { m.zero = 0; } n.finish("x", i + 1); m.end = i + 2; return [n, m]; }
let s = 0; for (let i = 0; i < 5000; i++) { const [n, m] = parse({ locs: i % 3 === 0 }, i); s += n.end + m.end + n.type.length + (n.loc ? n.loc.col : 1); }
console.log(s);
if (odd) {
  const show = x => console.log(JSON.stringify(x, (k, v) => v && v.args ? { ...v, args: v.args.length } : v), Object.keys(x).join());
  for (let i = 0; i < 400; i++) { const [n, m] = parse({ odd: true, first: i % 5 === 0, locs: i % 4 === 0 }, i); s += n.callee.raw.length + n.args.length; if (i % 57 === 0) { show(n); show(m); for (const k in m) s += k.length; const c = { ...m, last: 1 }; show(c); delete m.raw; show(m); m.raw = "again"; show(m); n.param(m).extra("kind", 5).extra("other" + i, i); show(n); const { type, raw, ...r } = m; show(r); Object.assign(n, { start: "text", loc: undefined, more: [] }); show(n); n.start = n; console.log(n.start.start === n, n.end); } }
  const a = node("a", 1); Object.defineProperty(a, "end", { get() { return 42; }, enumerable: true }); show(a); a.loc = a.end; show(a); Object.freeze(a); try { a.type = "b"; } catch (e) { console.log(e.name); } show(a); const b = Object.create(node("p", 7)); b.start = 8; console.log(b.type, b.start, Object.keys(b).join()); Object.setPrototypeOf(b, null); console.log(b.type, b.start);
}
console.log(s);
