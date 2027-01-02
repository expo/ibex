// Needs to be held: the result of search() while lastIndex is put back.
// Whatever isn't held is gone after this, with a collection at every chance.
const waste = () => { let l = []; for (let i = 0; i < 40; i++) l.push("waste " + i + " " + "z".repeat(i), { i }); return l.length; };
const text = s => ({ toString() { waste(); return s.split("").join(""); } }); // a new text that nobody else has
const p = new Proxy(/b/, { get(t, k) { waste(); const x = Reflect.get(t, k); return typeof x === "function" ? x.bind(t) : x; }, set(t, k, v) { waste(); t[k] = v; return true; } });
p.lastIndex = 3; console.log(RegExp.prototype[Symbol.search].call(p, text("aab"))); console.log(p.lastIndex);
class R extends RegExp { exec(s) { this.lastIndex = 9; const m = super.exec(s); return m && { get index() { waste(); return "was " + m.index; } }; } }
const r = new R("b"); console.log(r[Symbol.search](text("aab")));
