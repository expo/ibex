// A class field that covers a getter or setter of a class above it, or of its own class: reading and writing go to the field, as long as it is there.
"use strict";
const seen = [];
class Base { get opt() { return "above"; } set opt(v) { seen.push("opt " + v); } get read() { return "read above"; } set write(v) { seen.push("write " + v); } }
class Sub extends Base { opt = 10; read = "own"; write = "mine"; }
class Late extends Base { constructor(x) { super(); if (x) Object.defineProperty(this, "opt", { value: x, writable: true, configurable: true, enumerable: true }); } }
const a = new Sub(), b = new Base();
console.log(a.opt, a.read, a.write, b.opt, b.read, b.write, Object.keys(a).join());
a.opt = 11; a.write = 12; a.read = 13; a.opt += 1; a.opt++;
b.opt = 21; b.write = 22; try { b.read = 23; } catch (e) { console.log(e.constructor.name); }
console.log(a.opt, a.read, a.write, b.opt, seen.join());
function both(o, v) { o.opt = v; return o.opt; } function only(o) { o.write = 5; return o.write; }
console.log(both(a, 1), both(b, 2), both(new Sub(), 3), both(new Late(4), 5), both(new Late(0), 6), only(a), only(b), seen.join());
const { opt, read, ...rest } = a; console.log(opt, read, JSON.stringify(rest), JSON.stringify(a), "opt" in b, Object.hasOwn(b, "opt"));
for (let i = 0; i < 3; i++) { const s = new Sub(); s.opt = i; s.write += i; console.log(s.opt, s.write); }
class Early { constructor() { this.opt = 1; this.opt2 = 2; } set opt(v) { seen.push("early " + v); } set opt2(v) { seen.push("early2 " + v); } }
class Then extends Early { opt = 10; set(v) { this.opt = v; this.opt2 = v; return this.opt; } }
seen.length = 0; const t = new Then(); console.log(t.opt, t.opt2, t.set(7), Object.keys(t).join(), seen.join());
delete t.opt; console.log(t.set(8), t.opt, Object.keys(t).join(), seen.join());
