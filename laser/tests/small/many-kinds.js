// One place that reads a property of many kinds of values: with it, without it, from prototypes that change.
const docs = [], T = i => "k" + i;
function make(i) { switch (i % 12) {
  case 0: return { type: T(i % 5), a: i }; case 1: return { type: T(1), b: i, c: "x" }; case 2: return "text" + i; case 3: return [i, i + 1]; case 4: return { a: 1, z: i };
  case 5: return new P1(i); case 6: return new P2(i); case 7: return "ä" + i; case 8: return { type: undefined, q: i }; case 9: return i % 24 === 9 ? { type: T(2), hard: true } : { hard: i };
  case 10: return Object.create({ type: "above" }); default: { const o = { q: i }; if (i % 5) o.type = "late"; return o } } }
class P1 { constructor(i) { this.i = i; if (i % 3) this.type = "own" } get hard() { return "getter" } } class P2 extends P1 { constructor(i) { super(i); this.extra = i } soft() { return 1 } }
for (let i = 0; i < 240; i++) docs.push(make(i));
function count(l, m) { for (const d of l) { const t = d.type; m[t] = (m[t] ?? 0) + 1; const h = d.hard; m["h" + h] = (m["h" + h] ?? 0) + 1; if (d.soft) m.soft = (m.soft ?? 0) + 1 } return m }
const show = () => console.log(JSON.stringify(count(docs, {})));
show(); show();
P1.prototype.type = "from P1"; show(); show();
String.prototype.type = "from String"; show();
Object.prototype.soft = "everyone"; show(); show(); delete Object.prototype.soft; show();
Array.prototype.hard = "arrays"; show(); Array.prototype.hard = "arrays2"; show(); delete Array.prototype.hard;
delete String.prototype.type; delete P1.prototype.type; show();
Object.defineProperty(P2.prototype, "type", { get() { return "computed" + this.extra % 2 }, set(v) { Object.defineProperty(this, "type", { value: v, writable: true, configurable: true }) }, configurable: true }); show(); show();
delete P2.prototype.type; const byName = (o, k) => o[k]; let n = 0; const names = ["type", "hard", "a", "z", "i", "nothing", "constructor", "length", "0", "extra"];
for (let r = 0; r < 4; r++) for (const d of docs) for (const k of names) { const x = byName(d, k); n = (n * 31 + (x === undefined ? 1 : typeof x === "number" ? x : typeof x === "string" ? x.length : typeof x === "function" ? x.length + 5 : 3)) % 1000003 } console.log(n);
docs[5].type = "set"; delete docs[17].type; docs[0].extra = 1; delete docs[1].type; docs[3].type = "array"; show(); Object.setPrototypeOf(docs[4], { type: "other" }); show();
