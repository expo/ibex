// The sum of a text and an empty one is a text of its own: what grows later must not change the other one.
const none = [""].map(x => x)[0], long = n => { let s = ""; for (let i = 0; i < n; i++) s += "abc" + (i % 10); return s; };
function right(a, e) { let t = a + e; for (let i = 0; i < 50; i++) t += "z"; return t.length; }
function left(a, e) { let t = e + a; for (let i = 0; i < 50; i++) t += "z"; return t.length; }
function both(a, e) { let t = e + a + e; for (let i = 0; i < 50; i++) t += "z"; return t.length; }
function join(a, e) { let t = `${a}${e}`; for (let i = 0; i < 50; i++) t += "yy"; return t.length; }
for (const f of [right, left, both, join]) { const a = long(100), before = a.length, keep = a; const got = f(a, none); console.log(f.name, got - before, a.length === before, keep === long(100), a.endsWith("z") || a.endsWith("y")); }
let g = "", h = ""; for (let i = 0; i < 300; i++) g += "q"; h = g + none; for (let i = 0; i < 300; i++) h += "r"; console.log(g.length, h.length, g.includes("r"));
const box = { a: long(60) }; box.b = box.a + none; for (let i = 0; i < 40; i++) box.b += "w"; console.log(box.a.length, box.b.length, box.a === long(60));
console.log((none + none) === "", (none + none).length, none + none ? "true" : "false", [none + none + none].length);
