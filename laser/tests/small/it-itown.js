// An iterator that has a `next`, a `return` or an @@iterator of its own is asked for them, wherever it is gone over, and also if it gets them on the way.
const make = [() => new Map([[1, 2], [3, 4], [5, 6]]).keys(), () => new Set([1, 3, 5]).values(), () => [1, 3, 5].values(), () => "135"[Symbol.iterator](), () => new Map([[1, 2], [3, 4], [5, 6]]).entries(), () => new Uint8Array([1, 3, 5]).values()];
const log = [];
const heard = (it) => { it.return = function (x) { log.push("return" + (this === it)); return {}; }; return it; };
const other = (it) => { let n = 0; it.next = function () { return { value: "own" + n, done: n++ > 1 }; }; return it; };
const again = (it) => { it[Symbol.iterator] = function () { log.push("asked"); return [7, 8].values(); }; return it; };
function* over(x) { yield* x; }
const uses = {
  loop(x) { let s = ""; for (const y of x) s += y + ";"; return s; }, stop(x) { for (const y of x) return y; }, spread: (x) => [...x].join(";"), call: (x) => ((...l) => l.join(";"))(...x), from: (x) => Array.from(x).join(";"), mapped: (x) => Array.from(x, (y) => y + "!").join(";"),
  one(x) { const [a] = x; return a; }, all(x) { const [a, b, c, d, e] = x; return [a, b, c, d, e].join(";"); }, rest(x) { const [, ...l] = x; return l.join(";"); }, helper: (x) => x.map((y) => y).toArray().join(";"), take: (x) => x.take(1).toArray().join(";"), some: (x) => x.some(() => true),
  gen: (x) => [...over(x)].join(";"), set: (x) => [...new Set(x)].join(";"), wrap: (x) => Iterator.from(x).toArray().join(";"),
  begin(x) { const g = over(x); g.next(); g.return(5); return "left"; }, throws(x) { try { for (const y of x) throw 1; } catch (e) { return e; } },
  late(x) { let s = ""; for (const y of x) { s += y + ";"; heard(x); if (s.length > 5) break; } return s; }, swap(x) { let s = ""; for (const y of x) { s += y + ";"; if (s.length < 5) other(x); } return s; },
};
for (const what of [(x) => x, heard, other, again, (x) => heard(other(x)), (x) => Object.setPrototypeOf(x, heard(other({ [Symbol.iterator]() { return this; }, __proto__: Iterator.prototype })))]) {
  for (const name in uses) {
    const line = [];
    for (const f of make) { log.length = 0; let y; try { y = uses[name](what(f())); } catch (e) { y = e.name; } line.push(String(y) + (log.length ? "(" + log.join() + ")" : "")); }
    console.log(name, line.join(" | "));
  }
}
// Those that have nothing of their own still go the quick way.
let n = 0; const m = new Map([[1, 2], [3, 4]]); for (let i = 0; i < 100; i++) { const it = m.keys(); if (i % 10 === 0) it.i = i; for (const x of it) n += x + (it.i | 0); } console.log(n);
console.log("end");
