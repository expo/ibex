// Loops that the interpreter hands back in the middle: one of them, two, one in another, with what comes after them, and a way out in between.
const out = [];
function two(p, l) {
  let s = 0, t = "";
  for (let i = 0; i < l.length; i++) { s += l[i].n; if (l[i].out) { const k = { n: s + i, t: t + i, l: [s, i, t.length] }; k.sum = k.l.reduce((a, b) => a + b, 0); k.t += "!"; k.more = { ...k.l, p }; return k; } }
  for (let i = 0; i < l.length; i++) { t += l[i].n > 3 ? "x" : l[i].n; if (t.length > 900) t = ""; }
  return { n: s, t, l: [p] };
}
function nested(l, m) {
  let s = 0;
  a: for (let i = 0; i < l.length; i++) {
    for (let j = 0; j < m.length; j++) {
      s += l[i].n * m[j].n;
      if (l[i].out && m[j].out) break a;
      if (m[j].skip) { s -= 1; continue a; }
    }
    s += 0.5;
  }
  let d = 0;
  while (d * d < s && d < 2000) d++;
  return [s, d];
}
function caught(l) {
  let s = 0, bad = 0;
  for (const x of l) { try { s += x.n; if (x.out) throw new Error("e" + s); x.f?.(); } catch (e) { bad += e.message.length; if (bad > 40) return "many " + s; } }
  return s + " " + bad;
}
function over(m) {
  let s = 0, k = "";
  for (const [a, b] of m) { s += a; if (b.out) { k += a; continue; } for (let i = 0; i < 3; i++) s += b.n; }
  return s + k;
}
const row = (n, f) => Array.from({ length: n }, (_, i) => f(i));

const plain = (n) => row(n, (i) => ({ n: i % 5, out: false, skip: false })), odd = (n) => row(n, (i) => (i % 7 === 5 ? { skip: false, n: i % 3 + 0.5, out: false, f() { this.n++; } } : { n: i % 5, out: false, skip: false }));
const end = (l, i) => { l[i].out = true; return l; };
for (const l of [plain(1500), odd(1500), end(plain(1500), 1400), end(odd(1500), 3), end(odd(40), 39), plain(0), end(plain(3), 0)]) {
  out.push(two("p", l), nested(l.slice(0, 60), l.slice(-50)), caught(l), over(new Map(l.map((x, i) => [i, x]))));
  out.push(two(1.5, [...l, { n: "s", out: false }, { n: 1, out: false }]), nested(l.slice(0, 9), [{ n: 2n < 3 ? 2 : 1, out: true, skip: l.length > 40 }]), caught([...l, null, { n: "7" }, { get n() { return 1; } }]));
}
for (const x of out) console.log(JSON.stringify(x));
