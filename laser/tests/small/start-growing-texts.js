// Texts that get longer bit by bit, also in several places from the same beginning, and characters of two bytes that come late.
const code = (t) => { let h = 0; for (let i = 0; i < t.length; i++) h = h * 31 + t.charCodeAt(i) | 0; return t.length + ":" + h; };
const o = { text: "" }, p = { text: "" };
for (let i = 0; i < 400; i++) { o.text += "line " + i + "\n"; if (i === 200) p.text = o.text; if (i > 200) p.text += "other " + i + ";"; }
console.log(code(o.text), code(p.text), o.text.slice(-9, -1), p.text.slice(-10), o.text.startsWith(p.text.slice(0, 1500)));
// Many that go on from each one so far.
const all = ["begin".repeat(10)];
for (let i = 0; i < 300; i++) { const from = all[i * 7919 % all.length]; all.push(from + "<" + i + ">"); if (i % 3 === 0) all.push(from + i); if (i % 5 === 0) all.push(from + from.slice(0, 20)); }
let sum = 0; for (const t of all) sum = sum * 33 + t.length + t.charCodeAt(t.length - 1) + t.charCodeAt(t.length >> 1) | 0;
console.log(all.length, sum, code(all.join("|")), all[17], code(all[300]));
// Somebody has every one of them.
const list = []; { const q = { t: "" }; for (let i = 0; i < 300; i++) { q.t += String.fromCharCode(97 + i % 26); list.push(q.t); } }
console.log(list.every((t, i) => t.length === i + 1 && t.endsWith(String.fromCharCode(97 + i % 26))), list[299].slice(0, 30), list[5], new Set(list).size);
// Wide characters late: in the piece, in the beginning, only in between, and gone again.
const w = { a: "", b: "", c: "\u0416" };
for (let i = 0; i < 300; i++) { w.a += i === 250 ? "\u20ac" : "a"; w.b += i % 100 === 99 ? "\ud83d\ude00" : "bc"; w.c += "d"; }
console.log(code(w.a), w.a[249], w.a[250], w.a[251], code(w.b), w.b.indexOf("\ud83d"), [...w.b].length, code(w.c), w.c.slice(1) === "d".repeat(300), w.c.slice(1).length);
const narrow = w.c.slice(1); const t = { n: narrow }; for (let i = 0; i < 50; i++) t.n += "e"; console.log(code(t.n), t.n === "d".repeat(300) + "e".repeat(50));
// To itself, to nothing, and with what isn't a text.
const s = { t: "ab" }; for (let i = 0; i < 12; i++) s.t += s.t; for (let i = 0; i < 5; i++) { s.t += ""; s.t += s.t.slice(0, 3); } s.t += null; s.t += undefined; s.t += 1.5; s.t += [1, [2]]; s.t += { toString() { return s.t.slice(0, 2); } }; s.t += true;
console.log(code(s.t), s.t.slice(-40));
// What it looks like while it grows: as a name, compared, searched, cut, in lists.
const g = { t: "" }, names = {}; let hits = 0;
for (let i = 0; i < 200; i++) { g.t += (i % 10); names[g.t] = i; if (g.t === list[i]) hits += 1000; if (g.t.includes("789012")) hits++; if (names[g.t.slice(0, i)] === i - 1) hits++; if (g.t.lastIndexOf("0") >= i - 9) hits++; }
console.log(hits, Object.keys(names).length, names["0123456789"], g.t.split("9").length, JSON.stringify(g.t).length, g.t.replace(/0/g, "").length, g.t < list[3], g.t.at(-1), g.t.localeCompare("0"));
// In a cell, in a list, in a class, and in a variable of its own; and a copy made at each step.
function counter() { let t = ""; return { add(x) { t += x; return t.length; }, get: () => t }; }
const c = counter(); for (let i = 0; i < 300; i++) c.add("[" + i + "]"); const before = c.get(); c.add("!"); console.log(code(before), code(c.get()), before.endsWith("]"));
class K { #t = ""; static all = ""; add(x) { this.#t += x; K.all += x + ","; return this; } get text() { return this.#t; } }
const k = new K(); for (let i = 0; i < 300; i++) k.add(i % 2 ? "\u00e9" : "e"); console.log(code(k.text), code(K.all));
const a = [""]; let v = ""; for (let i = 0; i < 300; i++) { a[0] += i; v += i; if (i % 50 === 0) a.push(a[0]); } console.log(a.map(code).join(" "), a[0] === v);
// Long pieces, and a long beginning with short ones.
const b = { t: "z".repeat(100000) }, b2 = { t: b.t }; for (let i = 0; i < 100; i++) { b.t += "y"; b2.t += "x"; } b.t += "w".repeat(150000); b.t += "!"; console.log(code(b.t), code(b2.t), b.t.slice(99998, 100003), b2.t.slice(99998, 100003));
// Compiled code lets a text grow in its variable, and a function that has just given up, and goes on in the interpreter, keeps what the text is now.
{
  let out = "", wide = "\u4e2d"; const seen = [], small = new Uint8Array(2);
  function saved(list) { try { small.set([1, 2, 3], 1); } catch { list.push(out, wide); if (out === wide) list.push("never"); } return list.length; }
  function write(i) { out += "piece " + i + ";"; wide += i + "\u00e9"; }
  let n = 0; for (let i = 0; i < 900; i++) { write(i); if (i % 60 === 59) n += saved(seen); }
  console.log(n, out.length, seen.map(s => s.length).join(), seen.every(s => out.startsWith(s) || wide.startsWith(s)));
  function inside(k) {
    let t = "k" + k; const kept = [], add = x => { t += x; }, keep = () => { try { small.set([1, 2, 3], 1); } catch { kept.push(t); } };
    for (let i = 0; i < 600; i++) { add("part " + i + ","); if (i % 50 === 49) keep(); }
    return kept.map(s => s.length).join() + kept.every(s => t.startsWith(s)) + t.length + kept.at(-1).slice(-9);
  }
  console.log(inside(1), inside(22));
}
