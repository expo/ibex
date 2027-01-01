class A { constructor(x) { this.x = x; this.n = 0; } add(k) { this.n += k; return this; } get twice() { return this.x * 2; } }
class B extends A { constructor(x) { super(x); this.y = 1; } add(k) { return super.add(k + 1); } }
Object.defineProperty(A.prototype, "plus", { value: function (k) { return this.x + k; }, writable: true, configurable: true });
A.prototype.minus = function (k) { return this.x - k; };
Object.defineProperty(B.prototype, Symbol.iterator, { value: function* () { yield this.x; yield this.y; }, configurable: true });
Object.defineProperty(B.prototype, "size", { get() { return this.n; }, configurable: true });
let s = 0; const l = []; for (let i = 0; i < 300000; i++) { const b = i % 2 ? new B(i) : new A(i); b.add(i & 7); s += b.twice + b.plus(1) - b.minus(2) + b.n; if (i % 1000 === 1) l.push(b); }
for (const b of l) { const [x, y] = b; s += x + y + b.size; }
console.log(s, l.length, "plus" in l[0], Object.hasOwn(l[0], "plus"));
A.prototype.minus = function (k) { return 1; }; s = 0; for (const b of l) s += b.minus(1); console.log(s);
if (new Date().getTimezoneOffset() === 0) A.prototype.add = function () { return null; };
A.prototype.surprise = 7; const q = l[3].add(1); console.log(l[3].surprise, q && q.n); s = 0; for (const b of l) { const w = b.add(2); s += w === null ? 1 : w.n; } console.log(s);
