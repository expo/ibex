// Needs to be held: the text of replace() that a function starts another search in, with the same expression.
// Whatever isn't held is gone after this, with a collection at every chance.
const waste = () => { let l = []; for (let i = 0; i < 40; i++) l.push("waste " + i + " " + "z".repeat(i), { i }); return l.length; };
const text = s => ({ toString() { waste(); return s.split("").join(""); } }); // a new text that nobody else has
const r = /(\w)(\d)/g; console.log(text("a1 b2 c3").toString().replace(r, (m, a, b) => { const x = "z9 y8".replace(r, (n, c, d) => { waste(); return d + c; }); return a + b + "(" + x + ")"; }));
console.log("k1 k2 k3".replace(r, (m) => { r.lastIndex = 1; waste(); return r.test("xx q7") + "," + r.lastIndex; }));
