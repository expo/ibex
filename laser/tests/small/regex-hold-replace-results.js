// Needs to be held: what the function gave replace(), and the text.
// Whatever isn't held is gone after this, with a collection at every chance.
const waste = () => { let l = []; for (let i = 0; i < 40; i++) l.push("waste " + i + " " + "z".repeat(i), { i }); return l.length; };
const text = s => ({ toString() { waste(); return s.split("").join(""); } }); // a new text that nobody else has
const f = (m, i) => { waste(); return { toString() { waste(); return "#" + i + m.toUpperCase(); } }; }; console.log(/[a-c]/g[Symbol.replace](text("a-b-c-d-a-b-c"), f), /[a-c]/[Symbol.replace](text("--b--"), f));
console.log(/(\w+) (?<two>\w+)/g[Symbol.replace](text("one two, three four"), (m, a, b, at, s, g) => { waste(); return [b, a, at, s.length, g.two].join("/"); }));
