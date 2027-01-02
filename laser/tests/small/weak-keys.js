// Objects of compiled code as keys of WeakMap and WeakSet.
var foo = {}; var bar = {}; var baz = []; var map = new WeakMap([[foo, 0]]);
console.log(map.get(foo), map.has(foo)); map.set(bar, 1); console.log(map.get(bar)); map.set(baz, 2); console.log(map.get(baz), map.has(foo), map.has({}));
var s = new WeakSet([foo, baz]); console.log(s.has(foo), s.has(bar), s.has(baz)); const m = new Map([[foo, 1], [baz, 2]]); console.log(m.get(foo), m.get(baz), m.size);
// Keys keep the form that compiled code has for them, also when much is collected and when they change later.
class P { constructor(i) { this.i = i; this.l = [i] } }
const seen = new WeakMap(), marks = new WeakSet(); let kept = [];
for (let i = 0; i < 20000; i++) { const p = new P(i), q = { i, s: "s" + i }; seen.set(p, q); seen.set(q, i); seen.set(p.l, p); marks.add(q); if (i % 1000 === 0) kept.push(p) }
let sum = 0; for (const p of kept) { const q = seen.get(p); sum += q.i + seen.get(q) + (seen.get(p.l) === p) + marks.has(q) + marks.has(p) } console.log(sum, kept.length);
for (const p of kept) { p.extra = 1; p.i = "now text"; Object.defineProperty(p.l, "x", { value: 1 }) } console.log(kept.every((p) => seen.get(p).s === "s" + p.l[0] && seen.get(p.l) === p && p.extra === 1), seen.delete(kept[0]), seen.has(kept[0]));
const stack = []; for (let i = 0; i < 5; i++) stack.push({ i }); const out = []; while (stack.length) { const pop = stack.pop.bind(stack); out.push(pop().i) } console.log(out.join(), [].pop(), [1.5, 2].pop(), ["a"].pop());
