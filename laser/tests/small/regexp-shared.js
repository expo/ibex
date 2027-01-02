// Regular expressions in functions: a new one each time, which only sometimes shows.
const kept = new Set(), log = [];
function plain(s) { return /b(c)?/.test(s); }
function global_(s) { return /b/g.test(s); }
function sticky(s) { return s.replace(/b/y, "-"); }
function found(s) { const m = /(\d+)-(\d+)/.exec(s); return m ? m[1] + m[2] + m.index + m.length : "no"; }
function groups(s) { const m = s.match(/(?<a>x)(y)?/i); return m ? [m[0], m[2], m.groups.a, m.input === s] : null; }
function every(s) { return s.match(/[a-c]/g); }
function swap(s, f) { return s.replace(/[<>&]/g, f); }
function nested(s, n) { return s.replace(/a/g, (c, i) => (n ? "[" + nested(s, n - 1) + i + "]" : c)); }
function keeps() { const r = /k/; kept.add(r); return r.test("k"); }
function marks() { const r = /m/; r.seen = (r.seen || 0) + 1; return r.seen; }
function gives() { return /g/; }
function moves(s) { const r = /o/g; let n = 0; while (r.exec(s)) n += r.lastIndex; return n; }
function pieces(s) { return s.split(/,\s*/).length + s.search(/;/); }
let sum = 0;
for (let i = 0; i < 60; i++) {
  const s = "abc" + i + "-" + (i * 7) + (i % 3 ? "X" : "xY") + ", <b>&; foo" + (i % 5 ? "" : "bar");
  sum += plain(s) + global_("ab") + global_("ab") + moves(s) + pieces(s) + marks();
  if (i < 6) console.log(plain("x" + i), global_("b"), sticky("bb"), sticky("ab"), found(s), JSON.stringify(groups(s)), String(every(s)), swap(s, (c) => c.charCodeAt(0)), nested("aba", i % 3));
  keeps(); if (gives() === gives()) sum += 1e6;
}
console.log(sum, kept.size, found("none"), groups("zzz"), every("zzz"));
const re = "a1-b2".match(/(\w)(\d)/); Object.defineProperty(re, 1, { get() { log.push("got"); return "G"; } }); re[2] = "set";
for (let i = 0; i < 3; i++) log.push(re[0], re[1], re[2], re[3]);
console.log(log.join());
const test = RegExp.prototype.test, seen = new Set();
RegExp.prototype.test = function (s) { seen.add(this); return test.call(this, s); };
for (let i = 0; i < 4; i++) plain("b"); console.log(seen.size); RegExp.prototype.test = test;
const exec = RegExp.prototype.exec; RegExp.prototype.exec = function (s) { seen.add(this); return exec.call(this, s); };
for (let i = 0; i < 4; i++) { found("1-2"); every("abc"); } console.log(seen.size); RegExp.prototype.exec = exec;
const rep = String.prototype.replace; String.prototype.replace = function (a, b) { seen.add(a); return rep.call(this, a, b); };
for (let i = 0; i < 4; i++) swap("<>", "-"); console.log(seen.size);
