// yield* over a generator that hands on what an iterator of the program gives: the very object, and each asks for done itself
// Makes much, so that a place that was given back is soon somebody else's.
const kept = []; const mk = () => { for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] }; return kept.length; };
const whole = () => { let n = 0; for (const o of kept) { if (o.t !== "t" + o.i || o.l.length !== 2 || o.l[1].i !== o.i) n++; } return n; };   // how many of them somebody has written over
const O = { value: 1, done: false, extra: 7 }; const own = { [Symbol.iterator]() { return { next() { return O; } }; } };
const inner = (function* () { yield* own; })(), outer = (function* () { yield* inner; })(); console.log(outer.next() === O, outer.next() === O, outer.next().extra);
let n = 0; const log = [];
const liar = { [Symbol.iterator]() { return { next() { n++; let k = 0; const c = { v: "value " + n }; return { get done() { mk(); log.push("d" + k); return k++ > 0 && n % 3 === 0; }, get value() { mk(); log.push("v"); return { v: c.v }; } }; } }; } };
function* a() { const r = yield* liar; mk(); log.push("a ends"); return r; }
function* b() { const r = yield* a(); mk(); log.push("b got " + r.v); return r; }
for (let k = 0; k < 5; k++) { const g = b(); for (let i = 0; i < 4; i++) { const x = g.next(); mk(); log.push((x.value && x.value.v) + "," + x.done); } for (const x of b()) { log.push(x.v); mk(); } }
console.log(log.join(" ")); console.log(whole());
