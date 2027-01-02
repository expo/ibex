// Arrays that have properties with names too.
function named(i) { const l = []; l.at0 = i; l.push(i); l.push(i + 1, "x"); l.at0 = l.length; l.last = l[l.length - 1]; return l; }
let sum = 0; for (let i = 0; i < 50; i++) { const l = named(i); sum += l.at0 + l.length + l[0] + l[1]; if (l.last !== "x" || l[3] !== undefined || l.missing !== undefined) console.log("wrong"); }
console.log(sum, named(3), Object.keys(named(4)), JSON.stringify(named(5)));
const tries = [
  (l) => { Object.freeze(l); l.push(1); }, (l) => { Object.seal(l); l.push(1); }, (l) => { Object.preventExtensions(l); l.more = 1; }, (l) => { Object.defineProperty(l, "length", { writable: false }); l.push(1); },
  (l) => { Object.defineProperty(l, "ro", { value: 1 }); l.ro = 2; }, (l) => { Object.defineProperty(l, "acc", { get() { return "got"; }, set(x) { this.seen = x; }, configurable: true, enumerable: true }); l.acc = 5; },
  (l) => { l.length = 0; l.push("a"); }, (l) => { l[10] = 1; l.push("far"); }, (l) => { l.length = 100; l.push("end"); }, (l) => { l["2"] = "two"; l["07"] = "seven"; }, (l) => { Object.setPrototypeOf(l, { inherited: 1, push() { return "own"; } }); l.push(1); l.inherited = 2; },
  (l) => { delete l.at0; l.at0 = "again"; }, (l) => { l[Symbol.for("s")] = 1; }, (l) => { l.constructor = 5; }, (l) => { l.__proto__ = null; },
];
for (const t of tries) { const l = named(1); try { t(l); } catch (e) { console.log(e.name); } console.log(l.length, l[0], l[1], l[2], l.at0, l.seen, l.acc, l.inherited, Object.getOwnPropertyNames(l).join()); }
Object.defineProperty(Array.prototype, "above", { set(x) { this.took = x; }, get() { return "from above"; }, configurable: true });
{ const l = named(2); l.above = 7; console.log(l.took, l.above, Object.keys(l).join()); const m = []; m.above = 8; console.log(m.took, Object.keys(m).join()); }
delete Array.prototype.above; { const m = []; m.above = 9; console.log(m.above, Object.keys(m).join()); }
function read(o, k) { return o[k]; } class P { constructor() { this.a = 1; if (P.more) this.b = 2; } get c() { return 3; } }
const names = ["a", "b", "c", "d", "length", "0", "push"], things = [new P(), (P.more = 1, new P()), { a: 5 }, { b: 6, get c() { return 7; } }, named(1), "text", 5, Symbol.iterator, () => 1, new Map(), Object.create({ d: 8 })];
for (const o of things) console.log(names.map((n) => typeof read(o, n) === "function" ? "function" : String(read(o, n.slice(0, 1) + n.slice(1)))).join(), typeof o.defaultProps, typeof o.toString);
