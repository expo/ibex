// What an iterator has itself goes before what its class has, and what comes later before both.
const end = { done: true, value: undefined };
class A { constructor(n, own) { this.n = n; if (own) this.next = () => this.n-- > 0 ? { done: false, value: 100 + this.n } : end; } next() { return this.n-- > 0 ? { done: false, value: this.n } : end; } [Symbol.iterator]() { return this; } }
const sum = (x) => { let s = 0; for (const v of x) s += v; return s; };
const parts = (x) => { const [p, q] = x; return `${p} ${q}`; };
let out = []; for (let i = 0; i < 20; i++) out.push(sum(new A(4, i % 5 === 4)), parts(new A(5, i % 7 === 6)), [...new A(3, i % 6 === 5)].join());
class B extends A { }
B.prototype[Symbol.iterator] = function* () { yield 7; yield this.n; };
for (let i = 0; i < 20; i++) out.push(sum(new B(4, false)), Math.max(...new B(i)), new Map([...new B(2)].map((x) => [x, i])).size);
function Old(n) { this.n = n; } Old.prototype.next = function () { return this.n-- > 0 ? { done: false, value: this.n } : end; }; Old.prototype[Symbol.iterator] = function () { return this; };
for (let i = 0; i < 40; i++) { if (i === 20) Old.prototype.next = function () { return this.n-- > 0 ? { done: false, value: 1000 + this.n } : end; }; out.push(sum(new Old(3)), parts(new Old(3))); }
function Two(n) { this.n = n; } Two.prototype.next = function () { return this.n-- > 0 ? { done: false, value: this.n } : end; }; Two.prototype[Symbol.iterator] = function () { return this; };
let closed = 0; const first = (x) => { for (const v of x) return v; };
for (let i = 0; i < 40; i++) { if (i === 20) Two.prototype.return = function () { closed++; return {}; }; out.push(first(new Two(3)), closed); }
console.log(out.join(" "));
