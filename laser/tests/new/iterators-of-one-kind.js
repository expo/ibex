// Iterators of a Map and of a Set can have one kind in a compiled program, but not one prototype. Where the compiled code gives up,
// the interpreter must not remember the `next` of the one for the other.
const odd = { valueOf() { return 1; } };
const step = (it, x) => { const y = x * 2; return it.next().value + ":" + y; };
const maps = new Map([[1, 2], [3, 4]]), sets = new Set([5, 6]), out = [];
for (let i = 0; i < 200; i++) out.push(step(i % 3 ? maps.keys() : sets.keys(), i % 7 ? i : odd));
let sum = 0; for (const s of out) for (let i = 0; i < s.length; i++) sum = Math.imul(sum, 31) + s.charCodeAt(i) | 0;
console.log(sum, out.slice(0, 24).join());
const pairs = (it, x) => { const y = x * 2, r = it.next(); return r.done + "/" + r.value + ":" + y; };
console.log([maps.values(), sets.values(), maps.entries(), sets.entries(), "ab"[Symbol.iterator](), [7, 8].values()].map((it, i) => pairs(it, i % 2 ? odd : i) + pairs(it, odd)).join(" "));
