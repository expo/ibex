// Needs to be held: the source while toString() asks for the flags.
// Whatever isn't held is gone after this, with a collection at every chance.
const waste = () => { let l = []; for (let i = 0; i < 40; i++) l.push("waste " + i + " " + "z".repeat(i), { i }); return l.length; };
const text = s => ({ toString() { waste(); return s.split("").join(""); } }); // a new text that nobody else has
console.log(RegExp.prototype.toString.call({ get source() { waste(); return text("so" + "urce"); }, get flags() { waste(); return text("fl" + "ags"); } }));
