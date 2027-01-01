// Constructors that do something before super().
class A { constructor(x) { this.x = x } }
class B extends A { constructor(o) { const n = typeof o === "boolean" ? { v: o } : o ?? {}; const { v, w = 3 } = n; super(v); this.w = w } }
class C extends A { constructor(a) { if (a > 2) { super(a) } else { super(-a) } this.y = this.x + 1 } }
class D extends A { constructor(a) { if (a) super(a); this.z = 1 } }
class E extends A { constructor(a) { if (a) return { a }; super(1) } }
class F extends A { constructor(a) { for (let i = 0; i < a; i++) { if (i === 1) super(i) } } }
class G extends A { constructor(a) { const f = () => this; super(a); this.f = f() === this } }
class H extends A { constructor(a) { if (a === 1) throw new Error("before"); super(a) } }
const t = (f) => { try { return f() } catch (e) { return e.name + ": " + e.message } };
for (let i = 0; i < 3; i++) console.log(t(() => new B(true)), t(() => new B()), t(() => new B({ v: i, w: 1 })), t(() => new C(i + 1)), t(() => new D(i)), t(() => new E(i)), t(() => new F(i + 1)), t(() => new G(i)), t(() => new H(i)));
