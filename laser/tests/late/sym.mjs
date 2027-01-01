const tag = Symbol("tag"), other = Symbol("other");
class A { constructor(x) { this.x = x; if (x % 3 === 0) this[tag] = x; this.count = 0; } read() { return this[tag]; } none() { return this[other]; } bump() { this.count = this.count + 1; return this.count; } }
let s = 0; const l = []; for (let i = 0; i < 2000; i++) l.push(new A(i));
for (const a of l) s += a.read() === undefined ? 1 : 0; console.log(s, l[1].none());
A.prototype[tag] = 5; A.prototype[other] = "o"; A.prototype.count = 100; A.prototype.kind = undefined;
s = 0; for (const a of l) s += a.read() + a.bump(); console.log(s, l[1].none(), l[3].read(), l[4].read(), l[1].kind, Object.keys(l[1]).join());
Object.defineProperty(A.prototype, "read", { enumerable: true }); s = 0; for (const a of l) s += a.read(); console.log(s, Object.keys(A.prototype).join());
Object.defineProperty(A.prototype, "late", { get() { return this.x; }, set(v) { this.x = v * 2; }, configurable: true }); l[7].late = 4; console.log(l[7].x, l[7].late);
A.prototype.shown = 1; const names = o => { const r = []; for (const k in o) r.push(k); return r.join(); }; console.log(names(l[1]), names(l[3]));
if (new Date().getTimezoneOffset() === 0) { Object.defineProperty(A.prototype, "kind", { get() { return "g"; }, set(v) { this.x = -1; }, configurable: true }); }
s = 0; for (let i = 10; i < 20; i++) { l[i].kind = i; s += l[i].x; } console.log(s, l[12].kind, Object.hasOwn(l[12], "kind"));
