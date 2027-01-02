// Needs to be held: the constructor, the flags, the new expression, the text and the list of split().
// Whatever isn't held is gone after this, with a collection at every chance.
const waste = () => { let l = []; for (let i = 0; i < 40; i++) l.push("waste " + i + " " + "z".repeat(i), { i }); return l.length; };
const text = s => ({ toString() { waste(); return s.split("").join(""); } }); // a new text that nobody else has
class S extends RegExp { constructor(a, b) { waste(); super(a, b); waste(); this.own = b; } exec(s) { waste(); return super.exec(s); } }
class R extends RegExp { static get [Symbol.species]() { waste(); return S; } get flags() { waste(); return "i".concat("m"); } }
console.log(new R("\\s*(,|;)\\s*")[Symbol.split](text("one , two;three ;four"))); console.log(new R("(b)")[Symbol.split](text("aBcbd"), { valueOf() { waste(); return 4; } }));
console.log(new R("x")[Symbol.split](text(""))); console.log(new R("")[Symbol.split](text("")));
class Q extends RegExp { static get [Symbol.species]() { const own = waste(); return class extends RegExp { constructor(a, b) { super(a, b); this.own = own; } }; } get flags() { waste(); return "i".concat("m"); } }
console.log(new Q("(b)")[Symbol.split](text("aBcbd")));
