// Going over a Set, a Map or an array at one place, where the values come from places that are not always known.
const pick = (o, k) => o[k];
const box = { a: new Set([1, 2, 3]), b: [4, 5], c: new Set(["x"]), d: new Map([[1, 2], [3, 4]]) };
function sum(v, more) { let s = ""; const ids = more ? new Set(v.map((x) => x + 1)) : v; for (const id of ids) { s += id + ","; if (id === 2 && ids.add) ids.delete(3); if (id === 5 && ids.add && !ids.has(9)) ids.add(9); } return s; }
let out = "";
for (let i = 0; i < 300; i++) { out = sum(pick(box, i % 3 === 0 ? "b" : i % 3 === 1 ? "c" : "a"), false) + sum([1, 2, 3, i], true) + sum([4, i % 7], true); if (i % 50 === 0) box.a.add(i), console.log(out); }
function grow(s) { let n = 0; for (const x of s) { n += x; if (x < 40) { s.add(x + 7); s.delete(x - 7); } } return n; }
for (let i = 0; i < 40; i++) out = grow(i % 2 ? new Set([i]) : pick({ s: new Set([i, 1]) }, "s")) + " " + out;
console.log(out);
for (const [k, v] of pick(box, "d")) console.log(k, v);
try { sum(pick(box, "none"), false); } catch (e) { console.log(e.name); }
console.log(sum("a😀b", false), sum({ *[Symbol.iterator]() { yield 7; yield 8; } }, false));
const was = Set.prototype[Symbol.iterator]; Set.prototype[Symbol.iterator] = function () { return ["changed"][Symbol.iterator](); };
console.log(sum(box.a, false), sum([1], true)); Set.prototype[Symbol.iterator] = was; console.log(sum(box.a, false));
