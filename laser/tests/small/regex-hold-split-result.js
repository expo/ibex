// Needs to be held: what the program's own exec() gave split(), while its groups are read.
// Whatever isn't held is gone after this, with a collection at every chance.
const waste = () => { let l = []; for (let i = 0; i < 40; i++) l.push("waste " + i + " " + "z".repeat(i), { i }); return l.length; };
const text = s => ({ toString() { waste(); return s.split("").join(""); } }); // a new text that nobody else has
class R extends RegExp { exec(s) { const m = super.exec(s); waste(); return m && { get length() { waste(); return 3; }, get 1() { waste(); return "got " + m[0]; }, get 2() { waste(); return { made: waste() }; } }; } set lastIndex2(x) {} }
const l = new R("[,;]")[Symbol.split](text("a,b;c,d")); waste(); console.log(JSON.stringify(l));
// ... and while lastIndex becomes a number, and by a proxy
class P extends RegExp { exec(s) { const at = this.lastIndex; if (s[at] !== ",") return null; this.lastIndex = { valueOf() { waste(); return at + 1; } }; return new Proxy([",", "x" + at, "y" + at], { get(t, k) { waste(); return t[k]; } }); } }
console.log(JSON.stringify(new P(",")[Symbol.split](text("a,b,c"))));
