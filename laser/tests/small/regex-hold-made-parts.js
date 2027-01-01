// Needs to be held: the source, the flags and the prototype while new RegExp() makes texts of them.
// Whatever isn't held is gone after this, with a collection at every chance.
const waste = () => { let l = []; for (let i = 0; i < 40; i++) l.push("waste " + i + " " + "z".repeat(i), { i }); return l.length; };
const text = s => ({ toString() { waste(); return s.split("").join(""); } }); // a new text that nobody else has
const like = { get [Symbol.match]() { waste(); return true; }, get constructor() { waste(); return null; }, get source() { waste(); return text("a(b+)\\d"); }, get flags() { waste(); return text("gi"); } };
const F = new Proxy(function () {}, { get(t, k) { waste(); return k === "prototype" ? Object.create(RegExp.prototype, { mine: { value: "own " + waste() } }) : t[k]; } });
const r = Reflect.construct(RegExp, [like], F); waste(); console.log(r.source, r.flags, r.mine, r.exec("xABB7")); console.log(RegExp(like).source);
const s = new RegExp(text("[a-c]\\w"), { toString() { waste(); return "y".concat("s"); } }); waste(); console.log(s.source, s.flags, s.exec("b_"));
// The source of another expression, if that gets a new one meanwhile
const o = new RegExp(["(q+)", "z".repeat(20 + waste())].join("|"), "g"); console.log(o.source.length); const G = new Proxy(function () {}, { get(t, k) { o.compile("z"); waste(); return t[k]; } });
{ const n = Reflect.construct(RegExp, [o, "gi"], G); waste(); console.log(Object.getOwnPropertyDescriptor(RegExp.prototype, "source").get.call(n), o.source); }
