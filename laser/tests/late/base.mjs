class A { constructor(x) { this.x = x; if (x % 2) this.opt = x; } }
const l = []; for (let i = 0; i < 100; i++) l.push(new A(i)); let hits = 0, s = 0;
const put = (a, v) => { a.opt = v; }; for (const a of l) if (a.x > 90) put(a, 7);
if (new Date().getTimezoneOffset() === 0) Object.defineProperty(A.prototype, "opt", { get() { return -5; }, set(v) { hits++; }, configurable: true });
for (let i = 0; i < 100; i++) { put(l[i], i); s += l[i].opt; } const b = new A(3), c = new A(4); put(c, 1); console.log(hits, s, b.opt, c.opt, Object.keys(c).join());
