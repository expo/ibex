// Needs to be held: the text of match() while lastIndex goes on after an empty match.
// Whatever isn't held is gone after this, with a collection at every chance.
const waste = () => { let l = []; for (let i = 0; i < 40; i++) l.push("waste " + i + " " + "z".repeat(i), { i }); return l.length; };
const text = s => ({ toString() { waste(); return s.split("").join(""); } }); // a new text that nobody else has
const r = /x*/g, own = RegExp.prototype.exec; let at = 0; r.exec = function (s) { const m = own.call(this, s); waste(); return m; };
Object.defineProperty(r, "seen", { value: 1 }); console.log(r[Symbol.match](text("axxb😀c")));
class R extends RegExp { get lastIndex2() { return 0; } } const q = new R("(?:)", "gu"); q.exec = r.exec; console.log(q[Symbol.match](text("a😀b")).length);
