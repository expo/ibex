// `super` in methods of literal objects and of classes, in places that the training run did not get to.

class A { m(x) { return "A.m" + x; } get g() { return "A.g" + this.n; } set s(v) { this.t = "A.s" + v; } static f(x) { return "A.f" + x; } }
class B extends A { constructor() { super(); this.n = 5; }
  call(r) { if (r) return super.m(r); return 1; } get2(r) { if (r) return super.g; return 1; } put(r) { if (r) { super.s = r; return this.t; } return 1; } at(r, k) { if (r) return super[k](r); return 1; }
  putAt(r, k) { if (r) { super[k] = r; return this.t; } return 1; } arrow(r) { const f = () => super.m(r); return r ? f() : 1; } static st(r) { if (r) return super.f(r); return 1; } plain(r) { if (r) { super.zz = r; return this.zz; } return 1; } }
const parent = { m(x) { return "o.m" + x + this.n; }, get g() { return "o.g" + this.n; }, set s(v) { this.t = "o.s" + v; } };
const lit = { __proto__: parent, n: 7, call(r) { if (r) return super.m(r); return 1; }, get2(r) { if (r) return super.g; return 1; }, put(r) { if (r) { super.s = r; return this.t; } return 1; }, at(r, k) { if (r) return super[k](r); return 1; },
  putAt(r, k) { if (r) { super[k] = r; return this.t; } return 1; }, arrow(r) { const f = () => super.m(r); return r ? f() : 1; }, plain(r) { if (r) { super.zz = r; return this.zz; } return 1; } };
const t = f => { try { return f(); } catch (e) { return e.name + ": " + e.message; } };
for (let i = 0; i < 30; i++) for (const r of [0, 3, 0]) { const o = i % 2 ? new B() : lit; const l = [t(() => o.call(r)), t(() => o.get2(r)), t(() => o.put(r)), t(() => o.at(r, "m")), t(() => o.putAt(r, "s")), t(() => o.arrow(r)), t(() => o.plain(r)), t(() => B.st(r))]; if (i > 27) console.log(l.join(" | ")); }
