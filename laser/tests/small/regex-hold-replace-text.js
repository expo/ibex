// Needs to be held: the text and the replacement of replace() while they are made.
// Whatever isn't held is gone after this, with a collection at every chance.
const waste = () => { let l = []; for (let i = 0; i < 40; i++) l.push("waste " + i + " " + "z".repeat(i), { i }); return l.length; };
const text = s => ({ toString() { waste(); return s.split("").join(""); } }); // a new text that nobody else has
console.log(/b+/[Symbol.replace](text("aabbbcc"), text("[$&|$`|$']")), /b/g[Symbol.replace](text("abcabc"), text("-")));
const r = /(?<x>b)(c)?/g; console.log(r[Symbol.replace](text("abcab"), { toString() { waste(); return "<$<x>$2$1>"; } }));
const q = /b/y; q.lastIndex = { valueOf() { waste(); return 1; } }; console.log(q[Symbol.replace](text("abc"), text("<$&$&>")), q.lastIndex);
class R extends RegExp { exec(s) { waste(); return super.exec(s); } } console.log(new R("b", "g")[Symbol.replace](text("abcb"), text("($&)")));
