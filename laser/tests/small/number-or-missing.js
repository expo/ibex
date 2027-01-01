// Properties that are nearly always integers, and then something else. With recorded types, `odd` is empty in the first run.
class Box { constructor(n) { if (n >= 0) this.pos = 0; this.size = n; } add(n) { this.pos += n; return this.pos; } step() { this.pos++; return this.pos * 2; } get() { return this.pos; } }
class Any { constructor(n) { this.pos = 0; this.size = n; } add(n) { this.pos += n; return this.pos; } step() { this.pos++; return this.pos * 2; } get() { return this.pos; } }
const later = []; let out = 0;
for (let i = 0; i < 40; i++) for (const b of [new Box(i), new Any(i)]) { for (let k = 0; k < 5; k++) { out += b.add(k); out += b.step(); } out += b.get(); later.push(b); }
for (let i = 0; i < 40; i++) { const b = new Box(i); for (let k = 0; k < 5; k++) { out += b.add(k); out += b.step(); } out += b.get(); }
console.log(out);
const odd = process.argv.length > 2 ? [] : [0.5, -0, NaN, Infinity, -1, 2 ** 53, -(2 ** 53), 1e300, 4503599627370496, 4503599627370497, 9007199254740991, undefined];
const more = process.argv.length > 2 ? [] : ["7", undefined, null, true, 1.5];
for (const x of odd) { const b = new Box(3); b.pos = x; const g = b.get(); console.log(String(x), Object.is(g, x), b.add(1), b.step(), b.get()); const c = new Box(-1); console.log(c.get(), c.add(2), c.step(), "pos" in c); const d = new Box(1); d.size = x; console.log(Object.is(d.size, x), d.add(x), 1 / d.add(-0)); }
for (const x of more) { const b = new Any(3); b.pos = x; const g = b.get(); console.log(String(x), g === x, b.add(1), b.step(), b.get()); }
