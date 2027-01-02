// The same for literals, spreading, subclasses, and properties that come again very often.
const mk = (k) => { const o = { id: k }; if (k & 1) o.one = k; if (k & 2) o.two = "t" + k; if (k & 4) o.four = undefined; return o };
let s = ""; for (let i = 0; i < 8; i++) { const o = mk(i); s += JSON.stringify(o) + Object.keys(o).join("/") + Object.values(o).length; o.one = 5; o.two = "x"; s += Object.keys(o).join("/") + ";" } console.log(s);
const base = { a: 1, b: 2 }; const m = (x, y) => ({ b: 0, ...x, ...y, c: 3, a: 7 }); console.log(m(mk(3), base), m(base, mk(6)), JSON.stringify(m(mk(1), mk(2))));
class A { constructor(k) { this.k = k; if (k) this.opt = "o" + k } } class B extends A { constructor(k) { super(k); this.own = 1; if (!k) this.none = 2 } add() { this.late = 3; this.opt = "again" } }
for (const k of [0, 1]) { const b = new B(k); console.log(Object.keys(b).join(), JSON.stringify(b)); b.add(); console.log(Object.keys(b).join(), JSON.stringify(b), b) }
for (let i = 0; i < 700; i++) { const b = new B(1); if (i === 5) { for (let j = 0; j < 600; j++) { delete b.opt; b.opt = "n" + j; delete b.late; b.late = j } console.log(JSON.stringify(b)) } }
class G { constructor() { this.a = this.total; this.b = 1 } get total() { return this.b } } console.log(new G(), new G().total);
