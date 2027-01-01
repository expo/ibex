// Needs to be held: the list that match() makes, and the one that exec() gives.
// Whatever isn't held is gone after this, with a collection at every chance.
const waste = () => { let l = []; for (let i = 0; i < 40; i++) l.push("waste " + i + " " + "z".repeat(i), { i }); return l.length; };
const text = s => ({ toString() { waste(); return s.split("").join(""); } }); // a new text that nobody else has
const r = /./g; let n = 0; r.exec = function () { waste(); if (n++ > 12) return null; return { get 0() { waste(); return text("piece " + n); } }; };
console.log(r[Symbol.match]("whatever"));
