// Callbacks that make the array shorter that is being gone over.
const short = (l, k, f) => { let n = 0; const r = l[k]((x, i) => { n++; if (l.length > 2) l.length = 2; return f(x, i) }); console.log(k, n, r, r?.length) };
short([1, 2, 3, 4, 5], "map", () => 1);
const a = [1, 2, 3, 4, 5]; let n = 0; const m = a.map((x) => { a.length = 2; n++; return x * 2 }); console.log(m.length, n, m, m[2]);
const b = [1, 2, 3, 4, 5]; n = 0; console.log(b.find((x) => { b.pop(); n++; return x === undefined }), n, b.length);
const c = [1, 2, 3, 4, 5]; n = 0; console.log(c.findIndex((x) => { c.pop(); n++; return x === undefined }), n, c.length);
const d = [1, 2, 3, 4, 5]; n = 0; console.log(d.filter((x) => { d.shift(); n++; return true }), n, d.length);
const e = [1, 2, 3, 4, 5]; console.log(e.reduce((s, x) => { e.pop(); return s + x }, 0), e, e.some((x) => { e.pop(); return x > 5 }), e.every((x) => { e.pop(); return x < 5 }));
const t = (f) => { try { console.log(f()) } catch (x) { console.log(x.name) } };
