// Texts in objects and arrays that get something behind them again and again. Who had the old one keeps it as it was.
const out = [];
const sum = s => { let h = 7; for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) >>> 0; return s.length + ":" + h; };
class Out {
  constructor() { this.text = ""; this.parts = ["", ""]; this.map = { a: "" }; }
  add(x) { this.text += x; }
  at(i, x) { this.parts[i] += x; }
  named(k, x) { this.map[k] += x; }
}
const o = new Out(), kept = [];
for (let i = 0; i < 3000; i++) {
  o.add("line " + i + ";"); o.add(""); o.at(i & 1, i % 7 ? "x" + i : ""); o.named("a", i);
  if (i % 250 === 0) kept.push(o.text, o.parts[0], o.parts[1], o.map.a);
}
out.push(sum(o.text), sum(o.parts[0]), sum(o.parts[1]), sum(o.map.a), kept.map(sum).join(" "));

// Two that go on from the same text.
let base = { t: "" }; for (let i = 0; i < 100; i++) base.t += "0123456789";
const l = { t: base.t }, r = { t: base.t };
for (let i = 0; i < 50; i++) { l.t += "left" + i; r.t += "right" + i; if (i === 20) base.t += "own"; }
out.push(sum(l.t), sum(r.t), sum(base.t), l.t.startsWith(base.t.slice(0, 1000)), l.t === r.t, l.t.slice(990, 1010), r.t.slice(990, 1010));

// An older one that gets something else than what already came behind it.
const steps = []; let s = { t: "a".repeat(300) };
for (let i = 0; i < 20; i++) { steps.push(s.t); s.t += "b" + i; }
const other = steps.map((t, i) => { const q = { t }; q.t += "c" + i; q.t += "d"; return q.t; });
out.push(steps.map(sum).join(" "), other.map(sum).join(" "));

// Units that need more room, before and after it is long.
const w = { t: "" }, v = { t: "ä".repeat(280) };
for (let i = 0; i < 400; i++) { w.t += i === 350 ? "\u2028Ω" : "ab"; v.t += i % 50 ? "é" : "漢字"; }
out.push(sum(w.t), sum(v.t), w.t.length, w.t.codePointAt(700), v.t.indexOf("漢"), v.t.lastIndexOf("字"));

// Several behind it at once, and something that is empty on one side.
const m = { t: "z".repeat(260) }; let e = "", all = 0;
for (let i = 0; i < 300; i++) { m.t = m.t + e + i + e; m.t = `${m.t}${e}`; m.t = e + m.t; m.t = `${m.t}<${i}>`; all += m.t.length; }
out.push(sum(m.t), all);

// A variable that alone has a text, and one that got the same with nothing behind it.
let a = ""; const had = [];
for (let i = 0; i < 600; i++) { a += "n" + i; const b = a + e, c = e + a; if (i % 100 === 0) had.push(b, c); a += "!"; let d = a + e; d += "?"; if (i % 100 === 1) had.push(d); }
out.push(sum(a), had.map(sum).join(" "));

// As names and in Maps, compared, cut, and searched.
const k = { t: "" }, map = new Map(), obj = {};
for (let i = 0; i < 400; i++) { k.t += "k" + (i % 10); if (i % 40 === 0) { map.set(k.t, i); obj[k.t] = i; } }
let same = 0, again = ""; for (let i = 0; i < 400; i++) { again += "k" + (i % 10); if (map.has(again)) same += map.get(again); if (again in obj) same += obj[again]; }
out.push(same, k.t === again, k.t < again + "a", k.t.slice(400, 420), k.t.indexOf("k9k0", 300), k.t.split("k5").length, k.t.replace(/k9/g, "").length, JSON.stringify(k).length, /k3k4k5$/.test(k.t.slice(0, 412)));

// A text that has much behind it while the collector runs.
const g = { t: "" }; let junk = [];
for (let i = 0; i < 20000; i++) { g.t += "row " + (i % 97) + "\n"; junk.push([i, "" + i]); if (junk.length > 500) junk = []; }
out.push(sum(g.t), g.t.split("\n").length);
console.log(out.join("\n"));
