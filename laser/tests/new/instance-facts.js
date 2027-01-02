// What `instanceof` says about a value on each side, for classes, functions used as classes, and things that have been changed.
class A { constructor(x) { this.x = x; } get two() { return this.x * 2; } } class B extends A { constructor(x) { super(x); this.y = x + 1; } } class C { constructor(x) { this.x = 'c' + x; this.y = null; } }
function P(car, cdr) { this.car = car; this.cdr = cdr; } function Q(v) { this.car = v; } Q.prototype = new P(0, null);
const sum = (l) => { let t = 0; while (l instanceof P) { t += l.car; l = l.cdr; } return l === null ? t : t + ':' + l; };
console.log(sum(new P(1, new P(2, null))), sum(new P(1, 'end')), sum(null), sum(undefined), sum(7), sum(new Q(5)), sum(new P(1, new Q(2))));
const what = (v) => { if (v instanceof B) return 'B' + v.x + v.y + v.two; if (v instanceof A) return 'A' + v.x + v.two + v.y; if (!(v instanceof C)) return 'other ' + (v && v.x) + typeof v; return v.x + v.y; };
const all = [new A(1), new B(2), new C(3), { x: 4 }, null, undefined, 'text', 5, [6], Object.create(A.prototype), Object.create(B.prototype, { x: { value: 9 } })]; for (const v of all) console.log(what(v));
const walk = (t) => t instanceof P && t.car !== null ? new P(walk(t.car), t.cdr && walk(t.cdr)) : t; console.log(JSON.stringify(walk(new P(new P(1, 2), new P('a', null)))), JSON.stringify(walk('z')));
class Odd { static [Symbol.hasInstance](v) { return v === 3 || v === 'yes'; } } const odd = (v) => v instanceof Odd ? 'odd ' + v : 'not ' + (v === null ? 'null' : typeof v); console.log(odd(3), odd(4), odd('yes'), odd(null), odd(new Odd()));
const moved = new C(1); Object.setPrototypeOf(moved, B.prototype); console.log(what(moved)); const gone = new A(8); Object.setPrototypeOf(gone, null); console.log(what(gone)); Object.defineProperty(gone, 'z', { get() { return 1; } }); console.log(what(gone));
const extra = new B(3); extra.more = 1; delete extra.y; console.log(what(extra)); const pick = (v, K) => { if (v instanceof K) return v.x; return 'no'; }; console.log(pick(all[0], A), pick(all[0], B), pick(all[1], A), pick(all[2], A), pick(all[2], C), pick(4, C));
try { pick(all[0], {}); } catch (e) { console.log(e instanceof TypeError, e instanceof Error, e instanceof RangeError); }
const err = (f) => { try { return f(); } catch (e) { if (e instanceof RangeError) return 'range ' + e.message.length; if (e instanceof TypeError) return 'type'; return e instanceof Error ? e.message : String(e); } }; console.log(err(() => null.x), err(() => { throw new Error('plain'); }), err(() => { throw 'text'; }), err(() => new Array(-1)));
let g = new P(1, null); const both = () => { if (g instanceof P) { g = new C(2); return g instanceof P ? 'P' : g.x; } return g.y; }; console.log(both(), both()); P.prototype = {}; console.log(sum(new P(4, null)), what(g), g instanceof C);
for (let i = 0, v = new A(0); i < 60; i++) { v = v instanceof B ? new C(v.y) : v instanceof A ? new B(v.x + i) : new A(v.x.length); if (i % 20 === 19) console.log(what(v)); }
