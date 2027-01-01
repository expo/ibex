// drain: what is gone over and the list that is filled, while next runs
// Makes much, so that a place that was given back is soon somebody else's.
const kept = []; const mk = () => { for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] }; return kept.length; };
const whole = () => { let n = 0; for (const o of kept) { if (o.t !== "t" + o.i || o.l.length !== 2 || o.l[1].i !== o.i) n++; } return n; };   // how many of them somebody has written over
const from = (v, n) => ({ [Symbol.iterator]() { let i = 0; return { next() { mk(); return { done: i >= n, value: { v: v + i++ } }; } }; } });
for (let k = 0; k < 6; k++) { console.log([...from("a" + k, 12)].map(x => x.v).join()); console.log(Iterator.from(from("b" + k, 5)).toArray().map(x => x.v).join(), Math.max(...[...from(k, 3)].map(x => +x.v))); }
console.log(whole());
