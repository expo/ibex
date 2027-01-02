// call_it: what flatMap's function gives, while its Symbol.iterator runs
// Makes much, so that a place that was given back is soon somebody else's.
const kept = []; const mk = () => { for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] }; return kept.length; };
const whole = () => { let n = 0; for (const o of kept) { if (o.t !== "t" + o.i || o.l.length !== 2 || o.l[1].i !== o.i) n++; } return n; };   // how many of them somebody has written over
const one = v => ({ v: { v }, [Symbol.iterator]() { mk(); mk(); return [this.v.v, this.v.v + "!"].values(); } });
for (let k = 0; k < 8; k++) console.log([...[1, 2, 3].values().flatMap(x => one("v" + k + x))].join());
console.log(whole());
