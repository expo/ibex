// What a call gives does not matter if nobody looks at it: other kinds than before, and calls that throw.
let log = 0;
const give = [x => { log++; return x; }, x => { log += 2; }, x => { log += 3; return { x }; }, x => { log += 4; return [x]; }, x => { log += 5; return "s" + x; }, x => { log += 6; if (x === 77) throw new Error("77"); return null; }, x => { log += 7; return 1n; }, x => { log += 8; return x / 3; }];
function walk(t, d) { if (t !== null && typeof t === "object") { for (const k in t) walk(t[k], d + 1), k === "type" && (log += t[k].length); } return t; }
function run(f, x) { f(x); f(x), log++; void f(x); for (let i = 0; i < 2; f(i), i++); return log; }
class A { get g() { log += 9; return this; } m(x) { this.g; x.p; return x; } }
const tree = n => n ? { type: "t" + n, a: tree(n - 1), b: [n, tree(n - 1), "x", null, undefined, 1.5, true], c: n % 2 ? new Map() : /x/ } : "leaf";
const a = new A();
for (let r = 0; r < 90; r++) { const f = give[r < 40 ? 0 : r % give.length]; try { run(f, r); } catch (e) { log += e.message.length; } walk(tree(r < 40 ? 2 : 4), 0); a.m(r % 3 ? { p: 1 } : { q: 2, p: "z" }); }
console.log(log);
try { run(give[5], 77); } catch (e) { console.log(e.message, log); }
