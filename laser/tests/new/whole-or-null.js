// Fields that start as null or undefined and were whole numbers whenever the training run read them. With LATE they are other things too
const late = !!process.env.LATE, odd = late ? [null, undefined, -0, 2.5, NaN, 1e16, 2 ** 31, -(2 ** 53), Infinity, "7", true] : [3, 4];
class Holder { constructor() { this.id = null; this.at; this.n = undefined; } set(v) { this.id = v; this.at = v; this.n = v; return this; } }
const list = []; for (let i = 0; i < 64; i++) list.push(i * 3);
const read = (h) => list[h.id & 63]; const place = (h) => list[h.at]; const add = (h) => h.id + 100; const twice = (h) => h.n * 2 + h.at; const same = (h, i) => h.id === i; const less = (h, i) => h.n < i; const shift = (h) => h.id >> 1; const ask = (h) => h.id == null ? "none" : h.id + 1;
let sum = 0; const l = [], out = []; for (let i = 0; i < 40; i++) l.push(new Holder().set(i));
for (let r = 0; r < 300; r++) for (const h of l) sum += read(h) + place(h) + add(h) + twice(h) + (same(h, r) ? 1 : 0) + (less(h, 9) ? 1 : 0) + shift(h) + ask(h);
for (const v of odd) { const h = new Holder().set(v); for (const f of [read, place, add, twice, shift, ask]) out.push(Object.is(f(h), -0) ? "-0" : String(f(h))); out.push(same(h, v), less(h, 3)); }
if (late) { const h = new Holder(); out.push(read(h), place(h), add(h), ask(h), Object.is(h.set(-0).id, -0), typeof h.id); }
console.log(sum, out.join());
