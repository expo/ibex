// Needs to be held: the text of match() while the program's own exec() runs.
// Whatever isn't held is gone after this, with a collection at every chance.
const waste = () => { let l = []; for (let i = 0; i < 40; i++) l.push("waste " + i + " " + "z".repeat(i), { i }); return l.length; };
const text = s => ({ toString() { waste(); return s.split("").join(""); } }); // a new text that nobody else has
const r = /[a-c]+/g, own = RegExp.prototype.exec; r.exec = function (s) { waste(); return own.call(this, s); };
console.log(r[Symbol.match](text("abc xyz cab yyy b")), "abc xyz cab".concat(" tail").match(r));
// The text while the flags are asked for, and between two matches
class R extends RegExp { get flags() { waste(); return "g"; } exec(s) { const m = super.exec(s); return m && { get 0() { waste(); return { toString() { waste(); return "<" + m[0] + ">"; } }; } }; } }
console.log(new R("[a-c]+", "g")[Symbol.match](text("abc xyz cab yyy b")));
