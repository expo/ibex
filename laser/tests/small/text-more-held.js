// Something new comes from each function that is asked, and much more is made meanwhile. With a collection at every chance, all that isn't held is gone.
let junk = []; const waste = () => { junk = []; for (let i = 0; i < 40; i++) junk.push("waste " + i + " of the day, ".repeat(3)); return junk.length; };
let n = 0; const fresh = (t) => ({ toString() { waste(); return t.split("").join("") + "#" + n++ % 10; }, valueOf() { waste(); return 2; } }), num = (x) => ({ valueOf() { waste(); return x; } }), text = (t) => { let q = ""; for (const c of t) q += c; return q; };
const say = (...l) => { waste(); console.log(...l); }, P = String.prototype;
for (let i = 0; i < 3; i++) {
  for (const f of ["at", "charAt", "charCodeAt", "codePointAt", "slice", "substring", "substr", "repeat"]) say(f, P[f].call(fresh("self is a longer text"), num(3), num(9)));
  for (const f of ["indexOf", "lastIndexOf", "includes", "startsWith", "endsWith"]) { say(f, P[f].call(fresh("a longer text, a longer text, a longer text"), { toString() { waste(); return text("longer text"); } }, num(2)), P[f].call(fresh("0123456789"), { toString() { waste(); return text("456789"); } }, num(4))); }
  say(P.concat.call(fresh("first text"), fresh("second text"), fresh("third text"), num(4), fresh("fourth text"))); say(P.padStart.call(fresh("to be filled"), num(40), fresh("filling"))); say(P.padEnd.call(fresh("to be filled"), num(40), fresh("filling")));
  say(P.split.call(fresh("one, two, three, four"), { toString() { waste(); return text(", "); } }, num(3))); say(P.localeCompare.call(fresh("one of them"), fresh("one of them"))); say(P.normalize.call(fresh("ascii and é\u0301"), { toString() { waste(); return text("NFD"); } }));
  const word = { toString() { waste(); return text("a word"); } }, five = { toString() { waste(); return text("a word, a word, another, a word, a word"); } };
  say(P.replace.call(five, word, fresh("other"))); say(P.replaceAll.call(five, word, fresh("[$&|$`]"))); say(P.replaceAll.call(five, word, (m, p, t) => { waste(); return text(m + p + t.length); })); say(P.replaceAll.call(five, word, (m, p, t) => { waste(); return fresh(m + p + t); })); say(P.replace.call(five, word, (m, p, t) => fresh(m + p + t)));
  say(P.match.call(fresh("some text"), { toString() { waste(); return text("[a-z]+ "); } })[0]); say(P.search.call(fresh("some text"), { toString() { waste(); return text("te."); } })); say([...P.matchAll.call(fresh("some text"), { toString() { waste(); return text("[a-z]+"); } })].join());
  say(String.raw({ get raw() { waste(); return { get length() { waste(); return 4; }, get 0() { waste(); return fresh("zero"); }, get 1() { waste(); return text("one of these"); }, get 2() { waste(); return fresh("two"); }, 3: num(3) }; } }, fresh("first"), text("second one"), fresh("third")));
  say(String.raw(new Proxy({}, { get(t, k) { waste(); return k === "raw" ? new Proxy({}, { get(t, k) { waste(); return k === "length" ? num(5) : text("part " + String(k)); } }) : undefined; } }), fresh("x"), fresh("y")));
  say(String.fromCharCode(num(65), num(937), 66, num(67)), String.fromCodePoint(num(65), num(0x1f600), num(66)), String.fromCharCode(num(65), num(66)));
  class S extends String {} const made = Reflect.construct(String, [fresh("inner text")], new Proxy(S, { get(t, k) { waste(); return t[k]; } })); say(made.valueOf(), made instanceof S); say(new S(fresh("inner text")) + "", String(fresh("plain")));
  { let Q = new Proxy(function () {}, { get(t, k) { waste(); return k === "prototype" ? { tag: "by proxy" } : t[k]; } }); say(Reflect.construct(String, [{ toString() { Q = null; waste(); return text("text " + i); } }], Q).tag); }
  { let Q = new Proxy(class extends String { get twice() { return this + this; } }, { get(t, k) { waste(); return t[k]; } }); say(new Q({ toString() { Q = null; waste(); return text("proxy " + i); } }).twice); }
  { let Q = class extends String { constructor(x) { Q = null; super(x); } get twice() { return this + this; } }; say(new Q(fresh("only once")).twice); }
  say(new (class extends String { get twice() { return this + this; } })(fresh("no name")).twice);
  { let Q = class extends String { get twice() { return this + this; } }; const make = (x) => Reflect.construct(String, [x], Q); say(make({ toString() { Q = null; waste(); return text("by hand " + i); } }).twice); }
  { let Q = (() => { const f = function () {}; f.prototype = { tag: "bound" }; return f; })(); say(Reflect.construct(String, [{ toString() { Q = null; waste(); return text("x" + i); } }], Q).tag); }
  { const l = [class extends String { get twice() { return this + this; } }]; say(new l[0]({ toString() { l.length = 0; waste(); return text("from a list " + i); } }).twice); }
  { const l = [String, [{ toString() { l.length = 0; waste(); return text("spread " + i); } }], class extends String { get twice() { return this + this; } }]; say(Reflect.construct(...l).twice); }
  { let Q = class extends String { get twice() { return this + this; } }, B = Q.bind(null, { toString() { Q = B = null; waste(); return text("bound to it " + i); } }); say(new B().twice); }
  const bound = Reflect.construct(String, [fresh("a text")], (() => { const f = function () {}.bind(); Object.defineProperty(f, "prototype", { get() { waste(); return { mine: "yes" }; } }); return f; })()); say(bound.mine, P.valueOf.call(bound));
  const out = text("groups: $<one>, $<two>, $&, $1, $`, $'"), e = /x/g; let left = 2;
  e.exec = function () { waste(); if (!left--) { left = 2; return null; } const at = left * 5, y = { index: at, length: 3, 0: text("found it"), 1: text("group one"), 2: text("group two"), get groups() { waste(); return { get one() { waste(); return fresh("named one"); }, get two() { waste(); return text("named two"); } }; } }; return y; };
  say(P.replace.call(fresh("0123456789abcdefghij"), e, out)); say(P.replace.call(fresh("0123456789abcdefghij"), e, { toString() { waste(); return text("$<one>$<two>$&$1$2$'$`"); } }));
  const by = (f, more) => ({ get [Symbol[f]]() { waste(); return function (...l) { waste(); return text(f) + l.join("/"); }; }, ...more });
  say(P.replace.call(fresh("self"), by("replace"), fresh("second")), P.split.call(fresh("self"), by("split"), fresh("limit")), P.match.call(fresh("self"), by("match")), P.search.call(fresh("self"), by("search")), P.matchAll.call(fresh("self"), by("matchAll")));
  say(P.replaceAll.call(fresh("self"), by("replace", { get [Symbol.match]() { waste(); return true; }, get flags() { waste(); return { toString() { waste(); return text("dgi"); } }; } }), fresh("second")));
}
