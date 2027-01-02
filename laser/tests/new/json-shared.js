// JSON.parse shares names and short texts. Nothing of a program may notice, whatever their length, and after collections.
let sum = 0; const seen = new Map();
for (let round = 0; round < 6; round++) {
  const texts = [];
  for (let n = 0; n <= 18; n++) for (const c of ["a", "b", "\u00e9", "\u6771"]) { texts.push(c.repeat(n)); texts.push("x".repeat(n) + c); texts.push(c + "0".repeat(n)); }
  const back = JSON.parse(JSON.stringify(texts));
  for (let i = 0; i < texts.length; i++) if (back[i] !== texts[i] || back[i].length !== texts[i].length) throw new Error("text " + i);
  const o = JSON.parse(JSON.stringify(Object.fromEntries(texts.map((t, i) => [t, t + i]))));
  for (const t of texts) { if (o[t] !== t + texts.lastIndexOf(t)) throw new Error("name " + t); seen.set(t, (seen.get(t) ?? 0) + 1); }
  for (const l of ['{"length":1,"name":"length","value":"name"}', '{"name":"value","length":"name","value":2}']) { const r = JSON.parse(l); sum += String(r.length).length + r.name.length + String(r.value).length; }
  // A shared text that grows must not change for the others.
  const [p, q] = JSON.parse('["grow","grow"]'); let s = p; for (let i = 0; i < 40; i++) s += i; if (q !== "grow" || p !== "grow") throw new Error("grew");
  const cut = '["abcdefgh","abcdefghi","abcdefg","abcdefghijklmnop","abcdefghijklmnopq","abcdefghijklmno"]'; if (JSON.stringify(JSON.parse(cut)) !== cut) throw new Error("cut");
  for (let i = 0; i < 3000; i++) sum += JSON.parse('{"k' + i + '":"v' + (i % 50) + '"}')["k" + i].length;
}
// Lists of every kind, longer and shorter than what is looked at ahead, and changed on the way.
const lists = [[], [1], Array.from({ length: 9 }, (_, i) => i), Array.from({ length: 30 }, (_, i) => ({ i, l: [i, i + 1] })), [1, , 3, , , , , , , , , 12], Array.from({ length: 25 }, (_, i) => i / 2), "text of a list that is long".split("")];
for (const l of lists) console.log(l.reduce((a, x) => a + JSON.stringify(x), "").length, l.filter(x => x).length, l.flatMap(x => x?.l ?? [x]).length, l.map(x => typeof x).join("").length);
const shrink = Array.from({ length: 40 }, (_, i) => ({ i })); console.log(shrink.flatMap((x, i) => { if (i === 5) shrink.length = 12; return [x.i]; }).join());
console.log(sum, seen.size);
