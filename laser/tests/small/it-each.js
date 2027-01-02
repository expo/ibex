// tell_all: what is gone over and the thing that somebody is told, while that runs
// Makes much, so that a place that was given back is soon somebody else's.
const kept = []; const mk = () => { for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] }; return kept.length; };
const whole = () => { let n = 0; for (const o of kept) { if (o.t !== "t" + o.i || o.l.length !== 2 || o.l[1].i !== o.i) n++; } return n; };   // how many of them somebody has written over
const from = v => ({ [Symbol.iterator]() { let i = 0; return { next() { return { done: i > 3, value: { v: v + i++ } }; } }; } });
for (let k = 0; k < 6; k++) {
  const g = Object.groupBy(from("a" + k), x => { mk(); mk(); return x.v.endsWith("1") ? "one" : "more"; }); console.log(g.one.map(x => x.v).join(), g.more.map(x => x.v).join());
  const h = Map.groupBy(from("b" + k), x => { mk(); return 1; }); console.log(h.get(1).map(x => x.v).join());
  console.log(Array.from(from("c" + k), x => { mk(); return x.v; }).join());
}
// The key is an object: to make a text of it runs something too, and only then the thing goes into its list.
for (let k = 0; k < 6; k++) { const g = Object.groupBy(from("d" + k), x => ({ toString() { mk(); mk(); return "all"; } })); console.log(g.all.map(x => x.v).join()); }
const pair = v => ({ [Symbol.iterator]() { let i = 0; return { next() { const c = { v: v + i++ }; return { done: i > 3, value: { v: c, get 0() { mk(); return this.v.v; }, get 1() { mk(); return this.v; } } }; } }; } });
for (let k = 0; k < 6; k++) console.log([...new Map(pair("e" + k))].map(([a, b]) => a + b.v).join(), Object.entries(Object.fromEntries(pair("f" + k))).map(([a, b]) => a + b.v).join());
console.log(whole());
