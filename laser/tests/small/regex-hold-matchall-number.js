// Needs to be held: the new expression of matchAll() while lastIndex becomes a number.
// Whatever isn't held is gone after this, with a collection at every chance.
const waste = () => { let l = []; for (let i = 0; i < 40; i++) l.push("waste " + i + " " + "z".repeat(i), { i }); return l.length; };
const text = s => ({ toString() { waste(); return s.split("").join(""); } }); // a new text that nobody else has
const r = /[a-z]\d/g; r.lastIndex = { valueOf() { waste(); return 2; } }; console.log([...r[Symbol.matchAll](text("a1 b2 c3"))].map(m => m[0] + m.index).join()); console.log(typeof r.lastIndex);
