// Needs to be held: what exec() gave the iterator of matchAll() while its [0] becomes a text.
// Whatever isn't held is gone after this, with a collection at every chance.
const waste = () => { let l = []; for (let i = 0; i < 40; i++) l.push("waste " + i + " " + "z".repeat(i), { i }); return l.length; };
const text = s => ({ toString() { waste(); return s.split("").join(""); } }); // a new text that nobody else has
class R extends RegExp { exec(s) { const m = super.exec(s); waste(); if (m) Object.defineProperty(m, 0, { get() { waste(); return text(""); } }); return m; } }
const r = new R("b|c", "g"), it = r[Symbol.matchAll](text("abc😀cb")); let k = 0; for (const m of it) { waste(); console.log(m.index, m.input, m.length); if (++k > 6) break; }
// What the species gave, if the program finishes the iterator while it is asked for the next match
{ let inner = false, i2; const l = [];
  const S = function () { const seen = []; return { exec(s) { if (inner) return null; inner = true; l.push(i2.next().done); inner = false; return { get 0() { waste(); return ""; }, index: 7 }; },
    get lastIndex() { seen.push("asked"); l.push(seen.join("-")); return seen.length; }, set lastIndex(x) { seen.push("given " + x); l.push(seen.join("-")); } }; };
  i2 = RegExp.prototype[Symbol.matchAll].call({ flags: "g", lastIndex: 1, constructor: { [Symbol.species]: S } }, "abcabc"); const x = i2.next(); console.log(x.done, x.value.index, i2.next().done, l); }
