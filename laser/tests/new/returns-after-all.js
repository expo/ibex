// Calls that never came back while the notes were taken, and do now.
const calm = typeof process !== "undefined" && process.argv.length > 99;
let mode = 0;
const log = [];
class Box { constructor(n) { this.n = n; this.list = [n]; } get size() { if (mode === 0) throw new Error("size " + this.n); return this.list.length; } add(x) { if (mode === 0) throw new Error("add " + x); this.list.push(x); return this; } }
function fail(x) { if (mode === 0) throw new TypeError("fail " + x); return { x }; }
function outer(b, x) { log.push("in"); b.add(x); log.push("added " + x); return b.size; }
function second(x) { fail(x); log.push("second " + x); }
function third(x) { const r = fail(x); log.push("third " + r.x); return r; }
const render = { run(b) { b.each(second); return b; } };
Box.prototype.each = function (f) { for (const x of this.list) f(x); };
function tried(f) { try { return String(f()); } catch (e) { return e.name + ": " + e.message; } finally { log.push("done"); } }
function round(k) {
  const b = new Box(k);
  return [tried(() => outer(b, k + 1)), tried(() => second(k)), tried(() => third(k).x), tried(() => render.run(b).n), tried(() => { b.add(k); return b.size; })].join("|");
}
let sum = 0;
const count = (s) => { for (let i = 0; i < s.length; i++) sum = (sum * 33 + s.charCodeAt(i)) | 0; };
for (let i = 0; i < 200; i++) count(round(i % 7));
console.log(sum, log.length, round(3));
for (const m of [1, 0, 2, 1]) {
  mode = m; log.length = 0;
  for (let i = 0; i < 60; i++) count(round(i % 5));
  console.log(m, sum, log.length, round(4), log.slice(-12).join());
}
