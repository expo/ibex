// call_it: a function that a getter has just made, while it runs
// Makes much, so that a place that was given back is soon somebody else's.
const kept = []; const mk = () => { for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] }; return kept.length; };
const whole = () => { let n = 0; for (const o of kept) { if (o.t !== "t" + o.i || o.l.length !== 2 || o.l[1].i !== o.i) n++; } return n; };   // how many of them somebody has written over
const from = v => ({ get [Symbol.iterator]() { const c = { v: { v } }; mk(); return () => { mk(); mk(); let i = 0; return { next() { return { done: i > 1, value: c.v.v + i++ }; }, get return() { const d = { v: c.v }; return () => { mk(); mk(); console.log("end", d.v.v); return {}; }; } }; }; } });
for (let k = 0; k < 8; k++) { for (const x of from("a" + k)) { console.log(x); break; } console.log([...from("b" + k)].join(), new Set(from("c" + k)).size); }
console.log(whole());
