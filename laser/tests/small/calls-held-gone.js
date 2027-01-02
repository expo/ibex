// The parent gives another object, and then the rest of the constructor is done by the loop, since compiled code met something that it wasn't made for: from then on nobody else has that object.
const junk = [];
function churn(n = 40) { let last; for (let i = 0; i < n; i++) { last = { i, s: 'x' + i }; junk[i & 31] = last; } return last; }
const area = (o) => { const w = o.w, h = o.h; return w * h; };
class A { constructor(o) { this.v = area(o); if (o.give) return { v: 'given' + this.v, made: 1 }; } }
class A2 { constructor(o) { this.v = o.w + 1; const g = o.give; if (g) return g; } }
class A3 extends A { constructor(o) { super(o); this.a = o.w * 2; } }
class B extends A { constructor(o) { super(o); this.d = area(o); churn(); } }
class B2 extends A2 { constructor(o) { super(o); this.d = area(o); churn(); } }
class B3 extends A3 { constructor(o) { super(o); this.d = area(o); churn(); } }
class B5 extends A2 { #p = 5; constructor(o) { super(o); this.d = o.w * o.h; churn(); } p() { return this.#p; } static p(o) { return B5.prototype.p.call(o); } }
const usual = Array.from({ length: 20 }, (_, i) => ({ w: i, h: i % 3, give: null }));
const more = [{ w: '3', h: 2, give: null }, Object.create({ w: 5, h: 1, give: null }), new Proxy({ w: 2, h: 2, give: null }, {})];
const odd = [() => Object.create({ w: 5, h: 1, give: { q: 1 } }), () => ({ w: '3', h: 2, give: [1] }), () => new Proxy({ w: 2, h: 2, give: { q: 2 } }, {}), () => ({ w: 1.5, get h() { churn(); return 3; }, give: () => 1 }), () => Object.create({ w: 'x', h: 1, get give() { churn(); return { from: 'getter' }; } }), () => ({ w: 2, h: null, give: Object.create({ up: 1 }) })];
let n = 0; for (let k = 0; k < 300; k++) for (const o of usual) { n += new B(o).d + new B2(o).d + new B3(o).d + new B5(o).p(); }
for (const o of more) n += new B(o).d + new B2(o).d + new B3(o).d; console.log(n);
const show = (x) => typeof x === 'function' ? 'function ' + JSON.stringify({ ...x }) : JSON.stringify(x) + (Array.isArray(x) ? JSON.stringify({ ...x }) : '');
for (const C of [B, B2, B3, B5]) for (const f of odd) { let s = ''; for (let i = 0; i < 2; i++) { const x = new C(f()); churn(); s += show(x) + (x instanceof C) + (C === B5 ? B5.p(x) : '') + ' '; } console.log(C.name, s); }
