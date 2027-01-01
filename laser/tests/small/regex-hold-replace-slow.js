// Needs to be held: what the program's own exec() gave replace(), and the groups of each.
// Whatever isn't held is gone after this, with a collection at every chance.
const waste = () => { let l = []; for (let i = 0; i < 40; i++) l.push("waste " + i + " " + "z".repeat(i), { i }); return l.length; };
const text = s => ({ toString() { waste(); return s.split("").join(""); } }); // a new text that nobody else has
const own = RegExp.prototype.exec;
class R extends RegExp { exec(s) { waste(); const m = super.exec(s); if (!m) return m; const g = m.groups; return { get length() { waste(); return { valueOf() { waste(); return m.length; } }; }, get 0() { waste(); return text(m[0]); }, get 1() { waste(); return text(m[1]); }, get 2() { waste(); return m[2]; }, get index() { waste(); return text("" + m.index); }, get groups() { waste(); return g && { get n() { waste(); return "named " + m[2]; } }; } }; } }
for (const by of ["[$1|$2|$<n>|$&|$`|$']", (...a) => { waste(); return text(a.map(x => typeof x === "object" ? x.n : x).join("_")); }]) { console.log(new R("(\\w)(?<n>\\d)?", "g")[Symbol.replace](text("a1 b c3"), by)); console.log(new R("(\\w)(\\d)", "")[Symbol.replace](text("- a1 b2"), by)); }
