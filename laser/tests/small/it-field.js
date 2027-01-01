// field: what next gives, while its getters for done and value run
// Makes much, so that a place that was given back is soon somebody else's.
const kept = []; const mk = () => { for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] }; return kept.length; };
const whole = () => { let n = 0; for (const o of kept) { if (o.t !== "t" + o.i || o.l.length !== 2 || o.l[1].i !== o.i) n++; } return n; };   // how many of them somebody has written over
const from = v => { let i = 0; return { [Symbol.iterator]() { return { next() { return { v: { v: v + i++ }, get done() { mk(); return this.v.v === v + 3; }, get value() { mk(); return this.v.v; } }; } }; } }; };
for (let k = 0; k < 6; k++) { const l = []; for (const x of from("a" + k)) l.push(x); console.log(l.join(), [...from("b" + k)].join(), Array.from(from("c" + k), x => x + "?").join()); const [p, , q] = from("d" + k); console.log(p, q); }
console.log(whole());
