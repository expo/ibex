// Needs to be held: the source while compile() makes a text of the flags.
// Whatever isn't held is gone after this, with a collection at every chance.
const waste = () => { let l = []; for (let i = 0; i < 40; i++) l.push("waste " + i + " " + "z".repeat(i), { i }); return l.length; };
const text = s => ({ toString() { waste(); return s.split("").join(""); } }); // a new text that nobody else has
const r = /a/g; r.compile(text("(x)y+"), text("i")); waste(); console.log(r.source, r.flags, r.exec("aXYYy"), r.lastIndex); r.compile(/z\d/m); waste(); console.log(r.source, r.flags, r.test("z1"));
