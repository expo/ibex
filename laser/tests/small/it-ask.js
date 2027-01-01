// ask: the thing that filter lets through, while its function runs
// Makes much, so that a place that was given back is soon somebody else's.
const kept = []; const mk = () => { for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] }; return kept.length; };
const whole = () => { let n = 0; for (const o of kept) { if (o.t !== "t" + o.i || o.l.length !== 2 || o.l[1].i !== o.i) n++; } return n; };   // how many of them somebody has written over
const g = function* (v) { for (let i = 0; i < 5; i++) yield { v: v + i }; };
for (let k = 0; k < 8; k++) console.log([...g("a" + k).filter((x, i) => { mk(); mk(); return i % 2 === 0; }).map((x, i) => { mk(); return x.v + i; })].join(), g("b" + k).filter(x => { mk(); mk(); return true; }).toArray().map(x => x.v).join());
console.log(whole());
