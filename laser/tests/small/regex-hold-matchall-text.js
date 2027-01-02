// Needs to be held: the text, the constructor, the flags and the new expression of matchAll().
// Whatever isn't held is gone after this, with a collection at every chance.
const waste = () => { let l = []; for (let i = 0; i < 40; i++) l.push("waste " + i + " " + "z".repeat(i), { i }); return l.length; };
const text = s => ({ toString() { waste(); return s.split("").join(""); } }); // a new text that nobody else has
class R extends RegExp { static get [Symbol.species]() { waste(); return class S extends RegExp { constructor(a, b) { waste(); super(a, b); waste(); this.own = "own " + b; } }; } get flags() { waste(); return "d".concat("g"); } }
const r = new R("(\\w)(\\d)?", "g"); r.lastIndex = 1; const it = r[Symbol.matchAll](text("a1 b c3 d4")); waste();
for (const m of it) { waste(); console.log(m[0], m[1], m[2], m.index, m.indices[0].join(), m.input); }
// The flags, if the constructor doesn't keep them
class T extends RegExp { static get [Symbol.species]() { return function () { waste(); return /[a-z]\d/g; }; } get flags() { return ["d", "g"].join(""); } }
const t = new T("x"); t.lastIndex = { valueOf() { waste(); return 0; } }; console.log([...t[Symbol.matchAll]("a1 b2 c3")].join());
