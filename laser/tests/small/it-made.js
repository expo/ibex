// s_q_new: a class that was made just now, while its constructor runs
// Makes much, so that a place that was given back is soon somebody else's.
const kept = []; const mk = () => { for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] }; return kept.length; };
const whole = () => { let n = 0; for (const o of kept) { if (o.t !== "t" + o.i || o.l.length !== 2 || o.l[1].i !== o.i) n++; } return n; };   // how many of them somebody has written over
const cls = v => { const c = { v: { v } }; return k => k % 2 ? class { constructor(x) { mk(); mk(); this.x = c.v.v + x; } } : function (x) { mk(); mk(); this.x = c.v.v + x; }; };
const make = (f, k, x) => new (f(k))(x);
for (let k = 0; k < 10; k++) console.log(make(cls("a" + k), k, "x").x, make(cls("b" + k), k + 1, "y").x);
console.log(whole());
