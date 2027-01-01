// Generators and async functions stop and go on after a getter that a place has met on objects of several forms.
class A { constructor(x) { this.x = x } get v() { return this.x } } class B { constructor(x) { this.p = 0; this.x = x } get v() { return this.x * 2 } }
const l = []; for (let i = 0; i < 300; i++) l.push(new A(i), new B(i));
function* gen(o, k) { const g = o.v; yield g; const h = o.v; yield g + h + k; return "end" + o.v; }
async function wait(o, k) { const g = o.v; const w = await g; const h = o.v; await null; return w + h + k + o.v; }
async function* both(o, k) { const g = o.v; yield g; const h = await o.v; yield g + h + k; }
let gens = 0, waits = 0, boths = 0, bad = 0;
for (const o of l) { const got = [...gen(o, 1)].join(), v = o.v; if (got !== [v, v + v + 1].join()) bad++; const it = gen(o, 1); it.next(); it.next(); if (it.next().value !== "end" + v) bad++; gens++; }
for (const o of l) { const v = o.v; if (await wait(o, 1) !== v * 3 + 1) bad++; waits++; }
for (const o of l) { const v = o.v, got = []; for await (const x of both(o, 1)) got.push(x); if (got.join() !== [v, v + v + 1].join()) bad++; boths++; }
console.log(gens, waits, boths, "wrong:", bad);
