// fail: what was thrown, while return runs
// Makes much, so that a place that was given back is soon somebody else's.
const kept = []; const mk = () => { for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] }; return kept.length; };
const whole = () => { let n = 0; for (const o of kept) { if (o.t !== "t" + o.i || o.l.length !== 2 || o.l[1].i !== o.i) n++; } return n; };   // how many of them somebody has written over
const from = v => ({ [Symbol.iterator]() { return { v: { v }, next() { return { done: false, value: this.v.v }; }, return() { mk(); mk(); console.log("end", this.v.v); throw { other: 1 }; } }; } });
const t = (n, f) => { try { f(); } catch (e) { mk(); console.log(n, e.why && e.why.v, e instanceof Error ? e.message : ""); } };
for (let k = 0; k < 6; k++) {
  t("from", () => Array.from(from("a" + k), x => { throw { why: { v: x } }; }));
  t("group", () => Object.groupBy(from("b" + k), x => { throw { why: { v: x } }; }));
  t("map", () => new Map(from("c" + k)));
  t("some", () => Iterator.from(from("d" + k)).some(x => { throw { why: { v: x } }; }));
  t("help", () => Iterator.from(from("e" + k)).map(x => { throw { why: { v: x } }; }).next());
}
console.log(whole());
