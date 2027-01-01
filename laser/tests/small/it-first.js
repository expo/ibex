// s_take_first: what a pattern goes over and what it has so far, while next and return run
// Makes much, so that a place that was given back is soon somebody else's.
const kept = []; const mk = () => { for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] }; return kept.length; };
const whole = () => { let n = 0; for (const o of kept) { if (o.t !== "t" + o.i || o.l.length !== 2 || o.l[1].i !== o.i) n++; } return n; };   // how many of them somebody has written over
const from = v => ({ [Symbol.iterator]() { let i = 0; const c = { v }; return { next() { mk(); return { done: false, value: { v: c.v + i++ } }; }, return() { mk(); mk(); console.log("end", c.v, i); return {}; } }; } });
for (let k = 0; k < 6; k++) { const [a, b, c] = from("a" + k); console.log(a.v, b.v, c.v); let p, q;[p, q] = from("b" + k); console.log(p.v, q.v); (([x, y]) => console.log(x.v, y.v))(from("c" + k)); }
console.log(whole());
