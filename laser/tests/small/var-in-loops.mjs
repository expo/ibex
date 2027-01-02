// A `var` in a loop is one variable for all turns, and functions that use it see what the last turn put there.
const all = (fns) => fns.map((f) => f()).join();
function inFor() { const fns = []; for (var k = 0; k < 3; k++) { var v = k * 10; fns.push(() => v); } return all(fns); }
function inLet() { const fns = []; for (let k = 0; k < 3; k++) { var v = k * 10; fns.push(() => v); } return all(fns) + v; }
function inWhile() { const fns = []; let i = 0; while (i < 3) { var v = i; fns.push(() => v); i++; } return all(fns); }
function inDo() { const fns = []; let i = 0; do { { var v = i; } fns.push(() => v); } while (++i < 3); return all(fns); }
function ofList(l) { const fns = []; for (var x of l) fns.push(() => x); return all(fns); }
function ofParts(l) { const fns = []; for (var [x, { y }] of l) fns.push(() => x + y); return all(fns); }
function inObject(o) { const fns = []; for (var k in o) { fns.push(() => k); } return all(fns); }
function parts(l) { const fns = []; for (const o of l) { var { a, b: [c = 7] } = o; fns.push(() => a + c); } return all(fns); }
function once() { const fns = []; for (var i = 0, n = 3, twice = () => n * 2; i < n; i++) fns.push(() => n + twice()); return all(fns); }
function inner() { const fns = []; for (var f = () => { const g = []; for (var i = 0; i < 2; i++) { var w = i; g.push(() => w); } return all(g); }, j = 0; j < 2; j++) { for (var m = j * 5, e = 0; e < 1; e++) fns.push(() => m + f()); } return all(fns); }
function noValue() { const fns = []; for (let i = 0; i < 3; i++) { var v; if (i === 1) v = 4; fns.push(() => v); } return all(fns); }
function sets() { const fns = []; for (const i of [1, 2, 3]) { var v = i; fns.push({ get: () => v, set(x) { v = x; } }); } fns[0].set(9); return fns.map((f) => f.get()).join() + v; }
function caught() { const fns = []; for (let i = 0; i < 3; i++) { try { throw i; } catch (e) { var e = e + 10; fns.push(() => e); } } return all(fns) + e; }
function given(v) { const fns = []; for (let i = 0; i < 3; i++) { var v = v + i; fns.push(() => v); } return all(fns); }
function label() { const fns = []; go: for (const a of [1, 2]) for (const b of [3, 4]) { var v = a * b; fns.push(() => v); if (b === 3) continue go; } return all(fns); }
function* gives() { for (let i = 0; i < 3; i++) { var v = i; yield () => v; } }
async function waits() { const fns = []; for (let i = 0; i < 3; i++) { var v = await i; fns.push(() => v); } return all(fns); }
class C { static s = (() => { const fns = []; for (let i = 0; i < 3; i++) { var v = i; fns.push(() => v); } return all(fns); })(); m() { const fns = []; for (let i = 0; i < 3; i++) { var self = { i }; fns.push(() => self.i); } return all(fns); } }
for (let r = 0; r < 3; r++) console.log(inFor(), inLet(), inWhile(), inDo(), ofList([4, 5, 6]), ofParts([[1, { y: 2 }], [3, { y: 4 }]]), inObject({ p: 1, q: 2 }), parts([{ a: 1, b: [2] }, { a: 3, b: [] }]), once(), inner(), noValue(), sets(), caught(), given(1), label(), all([...gives()]), C.s, new C().m());
waits().then(console.log);
var tops = []; for (var t of [1, 2]) { var u = t * 2; tops.push(() => t + u); } console.log(all(tops));
