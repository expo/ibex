// Names that are cut out of long texts. The text goes away, and the name has to stay as it is, without keeping all of the text.
const names = {}, kept = [];
let seed = 7;
const next = () => (seed = seed * 1103515245 + 12345 & 0x7fffffff);
for (let i = 0; i < 150; i++) {
  const word = "name" + next().toString(36) + "_" + i;
  let text = ("." + i + ",").repeat(30000 + next() % 1000) + word + "=" + i + ";".repeat(40000);      // if each name kept its text, that would be more than there is
  const at = text.indexOf("name"), end = text.indexOf("=", at), k = text.slice(at, end);
  names[k] = i; kept.push(k.length);
  if (i % 10 === 0) names[text.substring(at, end) + "!"] = text.slice(end + 1, end + 1 + String(i).length);
  text = "";
}
const all = Object.keys(names);
console.log(all.length, kept.join(" "), all.slice(0, 4).join(" "), all.at(-1));
seed = 7; let right = 0;
for (let i = 0; i < 150; i++) { const word = "name" + next().toString(36) + "_" + i; next(); if (names[word] === i) right++; if (i % 10 === 0 && names[word + "!"] === String(i)) right++; }
console.log(right);
// Views of views, wide ones, and names that look like numbers.
let long = "x".repeat(5000) + "\u0416\u0417name\u0418" + "12345678901" + "4294967295" + "-256" + "y".repeat(5000);
const a = long.slice(4000, 6000), b = a.slice(900, 1100), from = b.indexOf("\u0416");
const o = {};
o[b.slice(from, from + 7)] = 1; o[b.slice(from + 2, from + 6)] = 2; o[b.slice(from + 7, from + 18)] = 3; o[b.slice(from + 18, from + 28)] = 4; o[b.slice(from + 28, from + 32)] = 5; o[b.slice(from + 7, from + 9)] = 6;
long = "";
for (let i = 0; i < 40; i++) { const junk = "z".repeat(100000) + i; if (junk.length < 5) console.log(junk); }
console.log(JSON.stringify(o), o["\u0416\u0417name\u0418"], o.name, o[12345678901], o[4294967295], o[-256], o[12], Object.keys(o).join());
// The same characters, narrow and wide: one name.
const wide = "\u0416abc\u0416abc".slice(1, 4), wider = ("\u0416" + "abc".repeat(3000)).slice(1, 4);
o.abc = 7; console.log(o[wide], o[wider], wide === "abc", wider in o, new Map([["abc", 8]]).get(wider), new Set([wide, wider, "abc"]).size);
// Many that come and go: the table gets large, and small again, and those that stay are found.
const stay = {}; let sum = 0;
for (let r = 0; r < 6; r++) {
  const t = {};
  for (let i = 0; i < 9000; i++) t["k" + r + "/" + i] = i;
  stay["k" + r + "/" + r * 17] = r; sum += Object.keys(t).length + t["k" + r + "/8999"];
}
for (let r = 0; r < 60; r++) { const t = {}; for (let i = 0; i < 50; i++) t["s" + r + "/" + i] = "pad".repeat(3000) + i; sum += t["s" + r + "/49"].length; }
console.log(sum, JSON.stringify(stay), stay["k3/51"], stay["k3/" + 51], stay[["k3", 51].join("/")], stay["k3/52"]);
// Symbols with a text that goes away, and names of functions.
const text = "head" + "described".repeat(1000), s = Symbol(text.slice(4, 13)), f = Symbol.for(text.slice(13, 22));
const g = { [text.slice(4, 13)]() {}, [s]() {}, get [text.slice(0, 4)]() { return 1; } };
console.log(s.toString(), f === Symbol.for("described"), Symbol.keyFor(f), g.described.name, g[s].name, Object.getOwnPropertyDescriptor(g, "head").get.name);
// Half of many names go away, and those that stay are found by a text that was made anew: also those that lie behind a gap in the table.
const manyName = i => "name " + (i * 7919 % 100003).toString(36) + " and " + (i * i * 31 % 1299709).toString(36), half = {};
function fill(to, from) { for (let i = from; i < 6000; i += 2) to[manyName(i)] = i; return Object.keys(to).length; }
function make(n) { const l = []; for (let i = 0; i < n; i++) l.push({ i, t: [i] }); return l.length; }
function look(from) { let found = 0, sum = 0; for (let i = from; i < 6000; i += 2) if (manyName(i) in half) { found++; sum += half[manyName(i)]; } return [found, sum]; }
fill({}, 0); fill(half, 1); fill({}, 0);
for (let round = 0; round < 2; round++) { for (let i = 0; i < 3; i++) make(20000); console.log(look(1), look(0), fill({}, 0)); }
fill(half, 1); console.log(Object.keys(half).length, manyName(1) in half, manyName(2) in half);
// Reading and writing by a text that was made just now, so that nobody knows its name yet: on objects of every kind, also where a getter, a setter or a frozen object is in the way.
const anew = s => (s + "|").slice(0, -1), odd = ["a", "", "__proto__", "constructor", "toString", "get", "set", "only", "up", "length", "name", "12", "-5", "-0", "0.25", "1e21", "4294967295", "\u0001a", "\u4e2d", "x".repeat(70), "x".repeat(17), "lastIndex", "prototype"];
const above = { up: "from above", get get() { return "got " + this.a; }, set set(x) { this.was = x; } };
const make1 = [() => Object.assign(Object.create(above), { a: 1, only: 2 }), () => Object.freeze({ a: 1, only: 2, __proto__: above }), () => { const o = { a: 1 }; Object.defineProperty(o, "only", { value: 5, configurable: true }); return o; }, () => [1, 2, 3], () => function f(a, b) {}, () => class { static a = 1; static get get() { return 7; } }, () => /x/g, () => new Map(), () => Object.create(null), () => Object.preventExtensions({ a: 1 }), () => new Uint8Array(20), () => new Proxy({ a: 1 }, { get: (t, k) => "p " + String(k), set: (t, k, v) => { t[k] = v; return true; } })];
const say = x => typeof x === "function" ? "f " + x.name : typeof x === "object" && x !== null ? "o " + Object.keys(x).length : typeof x + " " + String(x).slice(0, 12);
make1.forEach((f, i) => {
  const l = [];
  for (const k of odd) { const o = f(); let r = say(o[anew(k)]) + "," + say(o[anew(k)]); try { o[anew(k)] = 3; r += "," + say(o[anew(k)]); } catch (e) { r += "," + e.constructor.name; } r += "," + Object.keys(o).length + (anew(k) in o) + Object.hasOwn(o, anew(k)); l.push(r); }
  console.log(i, l.join(" / "));
});
for (const none of [null, undefined]) for (const f of [() => none[anew("a")], () => { none[anew("a")] = 1; }]) try { f(); } catch (e) { console.log(e.message); }
for (const x of [5, "text", true, 10n, Symbol.iterator]) console.log(say(x[anew("length")]), say(x[anew("toString")]), say(x[anew("a")]));
{ const o = {}; for (let i = -300; i < 300; i += 7) { o[i] = i; o[i / 8] = i; o[anew(String(i))] += 1; } let s = 0; for (const k in o) s += o[anew(k)]; console.log(Object.keys(o).length, s, Object.keys(o).slice(0, 5).join(), o[-6], o[-0.25]); }
