"use strict";
// A prototype that is frozen, or a frozen object that becomes one: its names can't be written to on what is below, not even where a class has a place for them.
const said = (f) => { try { f(); return "went"; } catch (e) { return e.name; } };
class D { constructor(x) { this.a = 1; if (x) this.b = 2; } b() { return 10; } } const d1 = new D(false), d2 = new D(true); console.log(said(() => { Object.freeze(D.prototype); d1.b = 77; }), Object.hasOwn(d1, "b"), typeof d1.b, d2.b);
delete d2.b; console.log(said(() => { d2.b = 88; }), Object.hasOwn(d2, "b"), typeof d2.b); const d3 = said(() => new D(true)); console.log(d3);
class E { constructor(x) { this.a = 1; if (x) this.c = 2; } } const e1 = new E(false), e2 = new E(true); Object.setPrototypeOf(E.prototype, Object.freeze({ c: 5 })); console.log(said(() => { e1.c = 1; }), JSON.stringify(e1), said(() => { e2.c = 3; }), JSON.stringify(e2));
class F { constructor(x) { this.a = 1; if (x) this.s = 2; } s() { return 1; } } const f1 = new F(false); Object.seal(F.prototype); console.log(said(() => { f1.s = 4; }), JSON.stringify(f1));
class G { constructor(x) { this.a = 1; if (x) this.valueOf = 2; } } const g1 = new G(false); console.log(said(() => { Object.freeze(Object.prototype); g1.valueOf = 7; }), Object.hasOwn(g1, "valueOf"), said(() => { const o = {}; o.toString = 1; }), said(() => { const o = { toString: 1 }; o.toString = 2; }));
