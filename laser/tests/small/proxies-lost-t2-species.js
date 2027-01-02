// The constructor of a list is an object that only the engine has, and its getter for Symbol.species is a proxy, whose handler has a getter for the trap
let got, last;
const MUCH = JSON.stringify(Array.from({ length: 3000 }, (_, i) => ({ i, s: "junk" + i, l: [i, "x" + i] })));
const churn = () => { [3, 1, 2].sort((a, b) => { last = [a]; return a - b; }); return JSON.parse(MUCH); };
const wipe = (d) => { let a = d, b = d, c = d, e = d, f = d, g = d, h = d; return d > 0 ? wipe(d - 1) + a + b + c + e + f + g + h : 0; };
const get = new Proxy(function () { got = typeof this + this.word.slice(0, 9); return undefined; }, { get apply() { churn(); return undefined; } });
let n = 0;
const alone = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i }); const x = Object.defineProperty({ word: n++ + "word".repeat(120) }, Symbol.species, { get }); for (let i = 0; i < 40; i++) l.push({ i }); return x; };
for (let i = 0; i < 3; i++) {
  const a = [1, 2, 3]; Object.defineProperty(a, "constructor", { get: alone }); wipe(9);
  try { console.log(a.map((x) => x + 1).join(), got); } catch (e) { console.log(e.message); }
}
