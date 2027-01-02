// s_q_step: a record of compiled code, while next runs
// Makes much, so that a place that was given back is soon somebody else's.
const kept = []; const mk = () => { for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] }; return kept.length; };
const whole = () => { let n = 0; for (const o of kept) { if (o.t !== "t" + o.i || o.l.length !== 2 || o.l[1].i !== o.i) n++; } return n; };   // how many of them somebody has written over
const from = v => ({ [Symbol.iterator]() { let i = 0; return { next() { mk(); return { done: i > 3, value: { v: v + i++ } }; } }; } });
const g = function* (v) { for (let i = 0; i < 4; i++) { mk(); yield { v: v + i }; } };
const all = s => { let r = ""; for (const x of s) r += x.v + " "; return r; };
for (let k = 0; k < 10; k++) console.log(all(from("a" + k)), all(g("b" + k)), all([{ v: k }]));
console.log(whole());
