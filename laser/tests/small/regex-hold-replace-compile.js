// Needs to be held: the compiled expression while the function that replace() calls gives the object another one.
// Whatever isn't held is gone after this, with a collection at every chance.
const waste = () => { let l = []; for (let i = 0; i < 40; i++) l.push("waste " + i + " " + "z".repeat(i), { i }); return l.length; };
const text = s => ({ toString() { waste(); return s.split("").join(""); } }); // a new text that nobody else has
const r = /(b)(?<n>c)?/g; let n = 0;
console.log("abcabxbcbbbc".replace(r, (...a) => { if (n++ === 1) { r.compile("x(y)(z)(w)", "gi"); waste(); for (let i = 0; i < 60; i++) new RegExp("other" + i + "[a-z]"); waste(); } return "<" + a.map(x => typeof x === "object" ? JSON.stringify(x) : x).join() + ">"; }));
console.log(r.source, r.flags, r.lastIndex, r.exec("aXyZw").length);
