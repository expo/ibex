// Array.from with a function that changes what it goes over.
const show = (x) => console.log(JSON.stringify(x));
function shorter(a) { return Array.from(a, (x) => { a.length = 1; return x; }); }
function longer(a) { return Array.from(a, (x) => { if (a.length < 5) a.push(9); return x; }); }
function empty(a) { return Array.from(a, (x) => { while (a.length > 0) a.pop(); return x; }); }
function more(m) { return Array.from(m, ([k, v]) => { if (m.size < 6) m.set(k + 10, v + "!"); if (k % 2) m.delete(k); return k + v; }); }
function sets(m) { return Array.from(m, (k) => { if (m.size < 20) m.add(k + 7); m.delete(k); return k; }).length; }
function texts(t) { let n = 0; return Array.from(t, (c, i) => { n += c.length; return c + i + n; }); }
for (let i = 0; i < 300; i++) { shorter([1, 2, 3]); longer([1, 2, 3]); empty([1, 2]); }
show(shorter([1, 2, 3])); show(longer([1, 2, 3])); show(empty([1, 2, 3]));
show(more(new Map([[1, "a"], [2, "b"], [3, "c"]])));
let n = 0; show(Array.from(new Set([1, 2, 3]), (k) => (n += k)));
show(texts("aé😀z")); show(texts(""));
const m = new Map([["x", 1], ["y", 2]]); show(Array.from(m.keys(), (k) => k + k)); show(Array.from(m.values(), (v) => v * 2)); show(Array.from(m.entries(), (e) => e.length));
show(Array.from([1, 2, 3], function (x) { return this.by * x; }, { by: 3 }));
const bad = (f) => { try { return f(); } catch (e) { return String(e); } };
show(bad(() => Array.from([1, 2, 3], (x) => { if (x === 2) throw new RangeError("two"); return x; })));
show(bad(() => Array.from(m, ([k]) => { if (k === "y") throw new Error(k); return k; })));
show(bad(() => Array.from("abc", (c) => { if (c === "c") return null.x; return c; })));
let odd = (x) => x + 1; const turned = (l) => Array.from(l, (x) => odd(x));
show(turned([1, 2])); odd = (x) => ({ x }); show(turned([1, 2])); odd = (x) => "t" + x; show(turned(new Set([1, 2]))); show(turned("ab"));
show(Array.from(new Set([5, 6]), (x, i) => [i, x])); show(Array.from(new Map([[1, 2]]), (x, i) => [i, x]));
