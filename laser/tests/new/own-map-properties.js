class M extends Map { get size2() { return 1 } }
function g(o) { return o.has }
function s(o) { return o.add }
const a = [];
for (let i = 0; i < 6; i++) a.push(new Map());
for (const m of a) g(m);
a[3].has = "mine"; Object.defineProperty(a[4], "has", { get() { return "got" } });
Object.setPrototypeOf(a[5], { has: "other" });
console.log(a.map(m => typeof g(m) == "function" ? "f" : g(m)).join());
const b = [new Set(), new Set(), new Set()];
for (const m of b) s(m);
b[1].add = 7; b[2].add = undefined;
console.log(b.map(m => typeof s(m) == "function" ? "f" : String(s(m))).join());
const k = "ha" + (a.length > 2 ? "s" : ""); 
console.log(a.map(m => typeof m[k] == "function" ? "f" : m[k]).join());
const x = new M(); x.has = 1; console.log(g(x), x.size2);
