// Needs to be held: the compiled expression of an object that nobody asked for since many collections.
// Whatever isn't held is gone after this, with a collection at every chance.
const waste = () => { let l = []; for (let i = 0; i < 40; i++) l.push("waste " + i + " " + "z".repeat(i), { i }); return l.length; };
const text = s => ({ toString() { waste(); return s.split("").join(""); } }); // a new text that nobody else has
const l = []; for (let i = 0; i < 40; i++) l.push(new RegExp("k(" + i + ")+(?<name" + i + ">x)?", "g")); for (let k = 0; k < 5; k++) { for (let i = 0; i < 300; i++) new RegExp("gone" + k + "_" + i); waste(); }
console.log(l.map((r, i) => { waste(); const m = r.exec("..k" + i + i + "x"); return m[1] + m.groups["name" + i] + r.lastIndex; }).join(" "));
