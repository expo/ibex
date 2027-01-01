// What generators of many functions have at one and the same place, also after something changes above them.
const isFn = x => typeof x === 'function';
const isIterator = v => typeof v === 'object' && v !== null && isFn(v.next) && isFn(v.throw) && isFn(v.return);
function* a() { yield 1 } function* b() { yield 2 } function* c() { return 3 } const d = function* () { yield* a() }, o = { *m() { yield 4 } };
class K { *it() { yield 5 } }
const all = [a, b, c, d, o.m, () => new K().it(), () => [1][Symbol.iterator](), () => ({ next: 1 }), () => ({ next() {}, throw() {}, return() {} }), () => new Map().keys(), () => Object.create(a())];
const out = [], look = w => { let s = ''; for (let i = 0; i < 400; i++) { const v = all[i % all.length](); const r = [isIterator(v), typeof v.next, typeof v.extra, String(v.mark)].join(); if (i >= 400 - all.length) s += r + ' ' } out.push(w + ': ' + s) };
look('at first');
b.prototype.mark = 'b'; look('one has something');
b.prototype.next = 7; look('one hides next');
delete b.prototype.next; delete b.prototype.mark; look('gone again');
const G = Object.getPrototypeOf(a.prototype); G.extra = () => 1; look('above all'); delete G.extra; look('not above all');
c.prototype = { mark: 'new' }; look('another prototype'); c.prototype = null; look('none');
Object.setPrototypeOf(d.prototype, { next() { return 'other' }, mark: 'far' }); look('other parent');
Object.defineProperty(a.prototype, 'mark', { get() { return this === undefined ? 'no' : 'getter' }, configurable: true }); look('getter');
const g = a(); g.next = 'own'; out.push([isIterator(g), typeof g.next, g.mark].join());
const save = G.throw; G.throw = undefined; look('no throw'); G.throw = save; look('throw again');
out.push([...b(), ...a()].join());
console.log(out.join('\n'));
