// far_length: what an iterator is over, while its length ends that very iterator
// Makes much, so that a place that was given back is soon somebody else's.
const kept = []; const mk = () => { for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] }; return kept.length; };
const whole = () => { let n = 0; for (const o of kept) { if (o.t !== "t" + o.i || o.l.length !== 2 || o.l[1].i !== o.i) n++; } return n; };   // how many of them somebody has written over
const from = v => { let n = 0, it; it = Array.prototype.values.call({ v: { v }, get length() { if (n++ === 0) { console.log(it.next().done); mk(); mk(); return 2; } return 0; }, get 0() { return this.v.v; } }); return it; };
for (let k = 0; k < 10; k++) { const it = from("a" + k); console.log(it.next().value, it.next().done); }
console.log(whole());
