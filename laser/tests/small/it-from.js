// iterator_from: the record and each prototype on the way, while a proxy says what comes next
// Makes much, so that a place that was given back is soon somebody else's.
const kept = []; const mk = () => { for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] }; return kept.length; };
const whole = () => { let n = 0; for (const o of kept) { if (o.t !== "t" + o.i || o.l.length !== 2 || o.l[1].i !== o.i) n++; } return n; };   // how many of them somebody has written over
const up = (n, last) => new Proxy({ n }, { get getPrototypeOf() { mk(); mk(); const t = { n: { n } }; return () => { mk(); console.log("asked", t.n.n); return n ? up(n - 1, last) : last; }; }, get(o, p) { return Reflect.get(o, p); } });
for (let k = 0; k < 6; k++) for (const last of [null, Iterator.prototype]) {
  let i = 0; const c = { v: "a" + k }; const o = { get next() { const d = { v: c.v }; return () => { mk(); return { done: i > 2, value: d.v + i++ }; }; } };
  Object.setPrototypeOf(o, up(2, last)); const it = Iterator.from(o); console.log(it === o, it.next().value, it.next().value);
}
console.log(whole());
