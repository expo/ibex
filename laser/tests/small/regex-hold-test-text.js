// Needs to be held: the text of test() while lastIndex becomes a number.
// Whatever isn't held is gone after this, with a collection at every chance.
const waste = () => { let l = []; for (let i = 0; i < 40; i++) l.push("waste " + i + " " + "z".repeat(i), { i }); return l.length; };
const text = s => ({ toString() { waste(); return s.split("").join(""); } }); // a new text that nobody else has
const r = /b+c \d/y;
for (let i = 0; i < 5; i++) { r.lastIndex = { valueOf() { waste(); return i; } }; console.log(r.test(text("aabbbc 7, aabbbc 8")), r.lastIndex); }
const once = i => { const r = new RegExp("b+" + "c".repeat(i), "g"); r.lastIndex = { valueOf() { waste(); return i; } }; return r; };
for (let i = 0; i < 4; i++) console.log(once(i).test("aabbbccc and more".concat(i)));
// The text while the program says what exec() is
class R extends RegExp { get exec() { waste(); return function (s) { waste(); return s.length === 11 && s[3] === "b" ? [s] : null; }; } } console.log(new R("b").test(text("aabbbbb and")));
