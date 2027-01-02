// A constructor gives a big integer or a symbol, which the training run never saw
const ALL = true;
class A { constructor(k) { this.ok = k; if (k === 1) return 123n; if (k === 2) return Symbol('s'); if (k === 3) return { other: 1 }; } }
class B extends A { constructor(k) { super(k); this.more = k + 1; } }
function F(k) { this.ok = k; if (k === 1) return 1n; if (k === 2) return Symbol.iterator; }
const tell = f => { try { const x = f(); return typeof x + ' ' + x.ok + ' ' + x.more; } catch (e) { return e.constructor.name; } };
for (let i = 0; i < 12; i++) { const k = ALL ? i % 4 : 0; console.log(k, tell(() => new A(k)), tell(() => new B(k)), tell(() => new F(k))); }
