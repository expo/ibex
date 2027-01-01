// Objects as tables: random names and numbers put in, read, taken out and listed, against a plain list of pairs that is searched from the front.
let seed = 20261229; const rnd = n => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n; };
const isNumber = k => /^(0|[1-9][0-9]*)$/.test(k) && +k < 4294967295;
class Slow {
  constructor() { this.l = []; }
  at(k) { for (let i = 0; i < this.l.length; i++) if (this.l[i][0] === k) return i; return -1; }
  put(k, x) { const i = this.at(k); if (i >= 0) this.l[i][1] = x; else this.l.push([k, x]); }
  take(k) { const i = this.at(k); if (i >= 0) this.l.splice(i, 1); }
  keys() { const n = this.l.filter(p => isNumber(p[0])).sort((a, b) => a[0] - b[0]), t = this.l.filter(p => !isNumber(p[0])); return n.concat(t).map(p => p[0]); }
}
const odd = ["00", "01", "-1", "1.5", "4294967294", "4294967295", "4294967296", "99999999999", "1e3", "", " 1", "constructor_", "__x"];
const name = most => { const r = rnd(20); return r < 11 ? String(rnd(most)) : r < 17 ? "k" + rnd(most) : r === 17 ? odd[rnd(odd.length)] : r === 18 ? String(4294967200 + rnd(100)) : "n" + rnd(9); };
let bad = 0, steps = 0, sum = 0;
function check(t, s, where) {
  const a = Object.keys(t).join("|"), b = s.keys().join("|");
  if (a !== b) { if (bad++ < 5) console.log("keys", where, a.slice(0, 200), "wanted", b.slice(0, 200)); }
  for (const k in t) if (t[k] !== s.l[s.at(k)][1]) { if (bad++ < 5) console.log("value of", k, where, t[k]); }
}
for (let round = 0; round < 260; round++) {
  const t = round & 1 ? {} : Object.create(null), s = new Slow(), most = [6, 20, 90, 400][round & 3], many = [12, 40, 150, 500][rnd(4)], takes = rnd(4);
  for (let i = 0; i < many; i++) {
    const k = name(most), what = rnd(10); steps++;
    if (what < 6) { t[k] = i; s.put(k, i); }
    else if (what < 6 + takes) { delete t[k]; s.take(k); }
    else { const p = s.at(k), x = Object.hasOwn(t, k) ? t[k] : undefined; sum += x === undefined ? 1 : x; if (x !== (p < 0 ? undefined : s.l[p][1]) || (k in t) !== (p >= 0)) if (bad++ < 5) console.log("read", k, round, i, x); }
    if (rnd(60) === 0) check(t, s, [round, i]);
  }
  check(t, s, [round, "end"]);
  for (let i = 0; i < 30; i++) { const l = s.keys(); if (!l.length) break; const k = l[rnd(l.length)]; delete t[k]; s.take(k); if (rnd(2)) { t[k] = -i; s.put(k, -i); } }
  check(t, s, [round, "after"]);
}
// down, up, and from both ends: each number comes in at another place
for (const order of [i => 299 - i, i => i, i => i & 1 ? 150 + (i >> 1) : 149 - (i >> 1), i => i * 7 % 300, i => i % 3 * 100 + i]) {
  const t = {}, s = new Slow(); t.a = 0; s.put("a", 0);
  for (let i = 0; i < 300; i++) { const k = String(order(i)); t[k] = i; s.put(k, i); if (i % 50 === 0) delete t[k], s.take(k); }
  t.b = 1; s.put("b", 1); check(t, s, "order");
}
console.log("tables", steps, sum, bad);
