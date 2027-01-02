// The constructor of a list is a proxy that only the engine has. Its handler has a getter for the trap, and the trap gets the proxy as receiver
let got, last;
const MUCH = JSON.stringify(Array.from({ length: 3000 }, (_, i) => ({ i, s: "junk" + i, l: [i, "x" + i] })));
const churn = () => { [3, 1, 2].sort((a, b) => { last = [a]; return a - b; }); return JSON.parse(MUCH); };
const wipe = (d) => { let a = d, b = d, c = d, e = d, f = d, g = d, h = d; return d > 0 ? wipe(d - 1) + a + b + c + e + f + g + h : 0; };
const handler = { get get() { churn(); return (o, k, r) => { if (k === "name") return "N"; got = typeof r + r.name; return undefined; }; } };
const alone = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i }); const x = new Proxy(function () {}, handler); for (let i = 0; i < 40; i++) l.push({ i }); return x; };
for (let i = 0; i < 6; i++) {
  const a = [1, 2, 3]; Object.defineProperty(a, "constructor", { get: alone }); wipe(9);
  try { console.log(i & 1 ? a.slice(1).join() : a.map((x) => x + 1).join(), got); } catch (e) { console.log(e.message); }
}
