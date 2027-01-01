// over_all: what is gone over, what came out so far, and the thing that find gives, while the function and next run
// Makes much, so that a place that was given back is soon somebody else's.
const kept = []; const mk = () => { for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] }; return kept.length; };
const whole = () => { let n = 0; for (const o of kept) { if (o.t !== "t" + o.i || o.l.length !== 2 || o.l[1].i !== o.i) n++; } return n; };   // how many of them somebody has written over
const g = function* (v) { for (let i = 0; i < 5; i++) { mk(); yield { v: v + i }; } };
for (let k = 0; k < 6; k++) {
  console.log(g("a" + k).reduce((a, x) => ({ s: { s: a.s.s + x.v } }), { s: { s: "" } }).s.s);
  console.log(g("b" + k).reduce((a, x) => ({ v: a.v + x.v })).v);
  console.log(g("c" + k).find(x => { mk(); mk(); return x.v.endsWith("3"); }).v, g("d" + k).some(x => { mk(); return false; }), g("e" + k).every(x => { mk(); return x.v.length > 1; }));
  Iterator.from({ i: 0, next() { mk(); return { done: this.i > 2, value: this.i++ }; } }).forEach((x, i) => { mk(); console.log(x, i); });
}
console.log(whole());
