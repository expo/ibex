// A constructor that gives something else than an object: the new object counts, also if a big integer or a symbol came back
class A { constructor(k) { this.ok = k; if (k === 1) return 123n; if (k === 2) return Symbol('s'); if (k === 3) return 'text'; if (k === 4) return 5; if (k === 5) return { other: 1 }; if (k === 6) return null; if (k === 7) return () => 7; } }
class B extends A { constructor(k) { super(k); this.more = k + 1; } }
class C extends A { constructor(k) { super(0); if (k === 1) return 5n; if (k === 2) return {}; if (k === 3) return undefined; } }
function F(k) { this.ok = k; if (k === 1) return 1n; if (k === 2) return Symbol.iterator; if (k === 3) return [1]; }
const tell = f => { try { const x = f(); return typeof x + ' ' + (x.ok ?? '-') + ' ' + (x.more ?? '-'); } catch (e) { return e.constructor.name + ' ' + e.message; } };
for (let k = 0; k < 8; k++) console.log(k, tell(() => new A(k)), tell(() => new B(k)), tell(() => new C(k)), tell(() => new F(k)));
