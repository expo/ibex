// Properties, elements and arguments that were one and the same value while the notes were taken, and are not any more.
let mode = 0;
const later = (x, y) => (mode === 0 ? y : x);
class State { constructor(k) { this.k = k; this.region = later({ first: k, last: k + 5 }, undefined); this.flag = later(k % 2 === 0, true); this.word = later("w" + k, "same"); this.none = later(k, null); } }
const others = [{ sep: 1 }, { height: 2, region: undefined }, { parent: 3, flag: true }, { a: 1, word: "same", none: null }];
function region(s) { const r = s.region; return r === undefined ? "none" : `${r.first}-${r.last}`; }
function flag(s) { return s.flag ? "yes" : "no"; }
function word(s) { return s.word + "!"; }
function none(s) { return s.none === null ? "null" : typeof s.none; }
function both(s) { const r = s.region, n = s.none, f = s.flag; return [r === undefined, n === null, f === true, r && r.first, n].join("/"); }
function first(l) { return l[0] === undefined ? "empty" : typeof l[0]; }
function args() { const a = arguments[0]; return a === undefined ? "nothing" : typeof a + arguments.length; }
function pass() { return args.apply(null, arguments); }
let sum = 0;
function round(i) {
  const s = i % 5 === 4 ? others[i % 4] : new State(i), l = [later({ i }, undefined), i];
  const t = [region(s), flag(s), word(s), none(s), both(s), first(l), args(later(i, undefined), 1), pass(later("x", undefined))].join();
  for (let k = 0; k < t.length; k++) sum = (sum * 31 + t.charCodeAt(k)) | 0;
  return t;
}
for (let i = 0; i < 400; i++) round(i);
console.log(sum, round(1), round(4));
for (const m of [1, 0, 1]) { mode = m; for (let i = 0; i < 100; i++) round(i); console.log(m, sum, round(2), round(3), round(9)); }
