"use strict";
// A setter or something read-only that is there already when its object comes to stand above others.
const seen = []; const p = { set b(v) { seen.push("p.b=" + v); }, get c() { return "c"; } }; Object.defineProperty(p, "d", { value: 4 });
class C { constructor(x) { this.a = 1; if (x) { this.b = 2; this.c = 3; this.d = 4; } } } const c1 = new C(false), c0 = new C(true); Object.setPrototypeOf(C.prototype, p);
const put = (o, x) => { try { o.b = x; } catch (e) { seen.push(e.message); } try { o.c = x; } catch (e) { seen.push(e.message); } try { o.d = x; } catch (e) { seen.push(e.message); } };
put(c1, 99); put(c0, 98); console.log(seen.join("\n"), JSON.stringify(c1), JSON.stringify(c0), Object.hasOwn(c1, "b"), Object.hasOwn(c1, "d")); seen.length = 0;
function F(x) { this.a = 1; if (x) this.b = 2; } F.prototype = { set b(v) { seen.push("F.b=" + v); }, m() { return this.a; } }; const f = new F(false), g = new F(true); f.b = 7; g.b = 8; console.log(seen.join(), JSON.stringify(f), JSON.stringify(g), f.m()); seen.length = 0;
function G(x) { this.a = 1; if (x) this.b = 2; } G.prototype.m = function () { return this.a; }; const h = new G(false), i = new G(true); Object.setPrototypeOf(G.prototype, p); h.b = 5; i.b = 6; console.log(seen.join(), JSON.stringify(h), JSON.stringify(i)); seen.length = 0;
class D extends C { constructor(x) { super(x); this.e = 5; } } const k = new D(false); k.b = 3; console.log(seen.join(), JSON.stringify(k)); seen.length = 0;
class E { constructor(x) { this.a = 1; if (x) this.q = 2; } } const e = new E(false), e2 = new E(true), up = {}; Object.setPrototypeOf(E.prototype, up); Object.setPrototypeOf(up, { set q(v) { seen.push("q=" + v); } }); e.q = 1; e2.q = 2; console.log(seen.join(), JSON.stringify(e), JSON.stringify(e2));
seen.length = 0; const mid = {}; Object.setPrototypeOf(mid, { set z(v) { seen.push("z=" + v); } }); function H(x) { this.a = 1; if (x) this.z = 2; } H.prototype = mid; const l = new H(false); l.z = 5; console.log(seen.join(), JSON.stringify(l)); seen.length = 0;
class I { constructor(x) { this.a = 1; if (x) this.z = 2; } } const n = new I(false), n2 = new I(true); I.prototype.__proto__ = new Proxy({}, { set(t, k, v) { seen.push("trap " + k + v); return true; } }); n.z = 1; n2.z = 2; console.log(seen.join(), JSON.stringify(n), JSON.stringify(n2));
