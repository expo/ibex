// Array.from: the method that a getter has just made, while a constructor of the program runs
// Makes much, so that a place that was given back is soon somebody else's.
const kept = []; const mk = () => { for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] }; return kept.length; };
const whole = () => { let n = 0; for (const o of kept) { if (o.t !== "t" + o.i || o.l.length !== 2 || o.l[1].i !== o.i) n++; } return n; };   // how many of them somebody has written over
class A extends Array { constructor() { mk(); mk(); super(); } }
for (let k = 0; k < 8; k++) { const l = A.from({ get [Symbol.iterator]() { const c = { v: { v: "a" + k } }; return function* () { yield c.v.v; yield c.v.v + "!"; }; } }, x => x + "?"); console.log(l.join(), l instanceof A); }
console.log(whole());
