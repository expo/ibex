// `super` begins at what the class has as its parent now, not at the one that it was written with. Compiled methods asked the wrong one.
{
  class A0 { constructor(n) { this.n = n; this.by = "A0"; } static who() { return "A0"; } up() { return "up0"; } get g() { return "g0"; } }
  class A1 extends A0 { constructor(n) { super(n); this.m = 2; } static who() { return super.who() + "1"; } up() { return super.up() + "1"; } get g() { return super.g + "1"; } set1() { super.x = 5; return this.x; } }
  class B0 { constructor(n) { this.n = -n; this.by = "B0"; } static who() { return "B0"; } }
  const f = n => { const a = new A1(n); return [a.n, a.by, a.m, a.up(), a.g, a.set1(), A1.who(), a instanceof A0].join(); };
  for (let r = 0; r < 6; r++) {
    if (r === 2) Object.setPrototypeOf(A1.prototype, { up() { return "new"; }, get g() { return "gn"; }, set x(v) { this.y = v; } });
    if (r === 4) Object.setPrototypeOf(A1, B0);
    try { console.log(r, f(r)); } catch (e) { console.log(r, e.name); }
  }
}
{
  class A0 { up() { return "up0"; } } class A1 extends A0 { up() { return super.up() + "1"; } } class A2 extends A1 { up() { return super.up() + "2"; } }
  class P { up() { return "p"; } }
  const f = () => new A2().up();
  for (let r = 0; r < 8; r++) {
    if (r === 2) Object.setPrototypeOf(A2.prototype, P.prototype);
    if (r === 4) Object.setPrototypeOf(A2.prototype, null);
    if (r === 6) A2.prototype.__proto__ = A1.prototype;
    try { console.log(r, f()); } catch (e) { console.log(r, e.name); }
  }
}
{
  class A0 { static s() { return "s0"; } static get t() { return "t0"; } } class A1 extends A0 { static s() { return super.s() + "1" + super.t; } }
  const f = () => A1.s();
  for (let r = 0; r < 4; r++) { if (r === 2) Object.setPrototypeOf(A1, class { static s() { return "other"; } static t = 7; }); console.log(r, f()); }
}
