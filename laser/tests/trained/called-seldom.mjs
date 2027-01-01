// Functions called in a branch that the training run never took: there they can be anything, a generator too, which only the interpreter can make.
const M = 1;
const all = []; const show = x => typeof x === "object" && x ? "{" + String(x) + "}" : String(x);
const tried = (f, ...xs) => { try { all.push(show(f(...xs))); } catch (e) { all.push(e.name); } };
function calls(f, n) { return f(n); }
function seldom(f, n, c) { if (c) { const a = f(-1), b = f(2) ^ 1; return show(a) + b; } return f(n); }
function seldomer(f, l, c) { if (c) { const a = l.map(f).map(show).join(); return a + l.find(f); } return l.length; }
function twice(f, n) { const a = f(n), b = f(n + 1); return show(a) + show(b); }
function maps(f, l) { return l.map(f).map(show).join(); }
function each(f, l) { let n = 0; l.forEach(f); for (const x of l) n += x; return n; }
function finds(f, l) { return l.find(f); }
function some(f, l) { return l.filter(f).join() + l.some(f) + l.reduce(f, 0); }
function swaps(f, s) { return s.replace(/b/g, f); }
function goes(f, n) { let s = 0; for (const x of { [Symbol.iterator]: f }) { s += x; if (s > n) break; } return s; }
function adds(f, n) { return n + { valueOf: f }; }
const plus = x => x + 1, more = x => x * 2, gen = function* (x) { yield x; yield 2; }, asks = async x => x, counts = function (x) { return arguments.length * 100 + arguments[0]; }, news = function (x) { return new.target ? 1 : x + 0.5; }, rest = (...l) => l.length * 10 + l[0], three = (a, b = 7, c = 9) => a + b * c, later = async function* (x) { yield x; }, list = () => [1, 2][Symbol.iterator]();
for (let r = 0; r < 12; r++) {
  const f = M && r % 2 === 1 ? gen : r % 3 ? plus : more, g = M && r % 4 === 3 ? asks : r % 3 ? plus : more;
  for (const h of [f, g]) { tried(calls, h, r); tried(twice, h, r); tried(maps, h, [1, 2, r]); tried(each, h, [1, r]); tried(finds, h, [0, 3, r]); tried(some, h, [0, 1, 2]); tried(swaps, h, "abc"); tried(adds, h, r); }
  for (const h of [f, g, Math.abs, ...(M ? [[counts, news, rest, three, class { }, later][r % 6]] : [])]) { tried(seldom, h, r, M && r % 5 > 2); tried(seldomer, h, [1, r], M && r % 5 > 2); }
  tried(goes, M && r % 2 === 1 ? gen : list, 1);
}
console.log(all.join(" "));
