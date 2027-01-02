// What a place gives is a known word as long as all objects are as expected. One comes from a constructor that is left to the interpreter
class A { constructor(k) { this.ok = k; if (k === 7) return { kind: 'other', ok: 'x', more: 3, flag: false, n: 2, none: 5 }; if (k === 8) return () => 7; } }
class B extends A { constructor(k) { super(k); this.kind = 'mine'; this.flag = true; this.n = 1; this.none = null; if (k > 5) { delete this.nothing; } } }
class C extends A { constructor(k) { super(k); } get kind() { return 'mine'; } get flag() { return true; } get n() { return 1; } get none() { return null; } }
const tell = f => { const x = f(); return x.kind + ' ' + x.flag + ' ' + x.n + ' ' + x.none + ' ' + typeof x + ' ' + (typeof x === 'object') + ' ' + (x.kind === 'mine' ? 'yes' : 'no') + ' ' + (x.flag ? 1 : 2) + ' ' + (typeof x === 'function'); };
for (let k = 6; k < 9; k++) console.log(k, tell(() => new B(k)));
const say = f => { const x = f(); return x.kind + ' ' + x.flag + ' ' + x.n + ' ' + x.none + ' ' + (x.kind === 'mine' ? 'yes' : 'no') + ' ' + (x.flag ? 1 : 2); };
for (let k = 6; k < 9; k++) console.log(k, say(() => new C(k)));
const type = f => { const t = typeof f(); switch (t) { case 'object': return 'an object'; case 'function': return 'a function'; default: return t; } };
for (let k = 6; k < 9; k++) console.log(k, type(() => new B(k)), type(() => new C(k)), [typeof new C(k)].join(), `${typeof new B(k)}`.length);
