// Needs to be held: the text, the old lastIndex and the result of search().
// Whatever isn't held is gone after this, with a collection at every chance.
const waste = () => { let l = []; for (let i = 0; i < 40; i++) l.push("waste " + i + " " + "z".repeat(i), { i }); return l.length; };
const text = s => ({ toString() { waste(); return s.split("").join(""); } }); // a new text that nobody else has
const r = /c+/g, own = RegExp.prototype.exec; r.exec = function (s) { waste(); const m = own.call(this, s); waste(); return m && { index: { found: "at " + m.index }, more: waste() }; };
for (let i = 0; i < 3; i++) { r.lastIndex = Object.assign([], { mine: "last " + i }); const x = r[Symbol.search](text("aabbcc")); waste(); console.log(x.found, r.lastIndex.mine); }
