// Needs to be held: the text of exec() while lastIndex becomes a number.
// Whatever isn't held is gone after this, with a collection at every chance.
const waste = () => { let l = []; for (let i = 0; i < 40; i++) l.push("waste " + i + " " + "z".repeat(i), { i }); return l.length; };
const text = s => ({ toString() { waste(); return s.split("").join(""); } }); // a new text that nobody else has
const r = /(b+)(?<rest>c)/g;
for (let i = 0; i < 5; i++) { r.lastIndex = { valueOf() { waste(); return i; } }; const m = r.exec(text("aabbbc and some more " + i)); console.log(m && [m.index, m[1], m.groups.rest, m.input], r.lastIndex); }
// An expression that nobody else has, either
const once = i => { const r = new RegExp("(b+)" + "c".repeat(i), "g"); r.lastIndex = { valueOf() { waste(); return i; } }; return r; };
for (let i = 0; i < 4; i++) { const m = once(i).exec("aabbbccc and more".concat(i)); console.log(m && [m.index, m[1], m.input]); }
