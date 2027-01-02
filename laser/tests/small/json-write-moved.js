// Circles through objects that have become another kind of object meanwhile, before they are written or while they are.
const t = (f) => { try { return f(); } catch (e) { return e.name + ": " + e.message; } }; const say = console.log;
class A { constructor(n) { this.n = n; this.to = null; this.y = [n]; } } class B extends A { constructor(n) { super(n); this.z = "z"; } get extra() { return 1; } }
for (let i = 0; i < 3; i++) {
  { const a = new A(i), h = { a }; delete a.y; h.b = Object.assign(a, { q: 1, r: 2 }); a.to = h.b; say(t(() => JSON.stringify(h)), t(() => JSON.stringify(a))); }
  { const a = new A(i), l = [a, a]; Object.defineProperty(a, "w", { get() { return l; }, enumerable: true }); say(t(() => JSON.stringify(a)), t(() => JSON.stringify(l))); }
  { const b = new B(i), o = { b, get c() { delete b.n; b.late = i; b.to = this; return b; } }; say(t(() => JSON.stringify(o))); }
  { const b = new B(i), o = { toJSON() { b.more = 1; delete b.z; b["k" + i] = Object.freeze(b); return [b]; } }; b.to = o; say(t(() => JSON.stringify(b)), t(() => JSON.stringify([b, o]))); }
  { const a = new A(i); a.to = new Proxy(a, { get(o, k) { if (k === "y") { o.y = o; o.t = 1; delete o.n; } return o[k]; } }); say(t(() => JSON.stringify(a))); }
  { const a = new A(i), b = new B(i); a.to = b; b.to = a; b.name = a; say(t(() => JSON.stringify([1, { a }]))); a.to = b.name = null; b.to = [a, a, Object.create(a)]; say(t(() => JSON.stringify(b, null, 1))); }
}
