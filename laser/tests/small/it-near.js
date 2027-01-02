// near: an iterator that nobody else knows, while its getters for next and return run
// Makes much, so that a place that was given back is soon somebody else's.
const kept = []; const mk = () => { for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] }; return kept.length; };
const whole = () => { let n = 0; for (const o of kept) { if (o.t !== "t" + o.i || o.l.length !== 2 || o.l[1].i !== o.i) n++; } return n; };   // how many of them somebody has written over
const own = v => ({ [Symbol.iterator]() { return { v: { v }, i: 0, get next() { mk(); return this.step; }, get return() { mk(); return this.end; }, step() { return { done: this.i > 2, value: this.v.v + this.i++ }; }, end() { console.log("end", this.v.v, this.i); return {}; } }; } });
for (let k = 0; k < 8; k++) { for (const x of own("a" + k)) { if (x === "a" + k + "1") break; } console.log([...own("b" + k)].join(), [...own("c" + k)[Symbol.iterator]().step().value].join("")); }
console.log(whole());
