// Things that are made and never looked at, in front of loops and inside them, while calls go on that could change the form of any object. What isn't made can't be tested either.
let steps = 0; const tick = () => { if (++steps > 1e6) throw new RangeError('enough'); }; const out = []; const log = (...xs) => { out.push(xs.map(String).join(' ')); return xs[0]; };
class C { constructor(n) { this.n = n; } up() { this.n++; return this; } }
const one = (l, q) => { const v = function (x) { return x | 0; }; new C(-7).n = q; for (const [a, b] of new Map(l)) { tick(); try { const w = (x => v(x) + 1); } catch (e) { log('caught', e); [1.5, 2][[1000, 5].indexOf(b)] += 1e3 + new Float64Array(4)[b]; } } return 'one'; };
const two = (l, q) => { const v = { n: q, f: (x) => x + q }; const u = [v, v]; let s = 0; for (const a of l) { tick(); const w = () => v.f(a) + u.length; const { n, ...rest } = v; s += a; } for (let i = 0; i < 3; i++) { tick(); const w = [() => u[i], v.n, rest => v]; s += i; } return s; };
const three = (q) => { const c = new C(q), d = new C(c); let s = 0; do { tick(); const w = () => c.up().n; const k = d.n; s++; } while (s < 4); for (const x of [q, q].filter(y => y > 0)) { tick(); log(new C(x).up().n); const { n: a, m: b } = { n: 7, m: d }; } return s; };
for (let r = 0; r < 12; r++) { log(one([['k', 3], ['l', 255]], r % 4 === 3 ? '7' : 100)); log(two([1, 2, 3], r % 3 ? r : 'q')); log(three(r % 5 ? r : -1)); if (r === 7) C.prototype.up = function () { this.m = 1; return this; }; }
console.log(steps, out.join('\n'));
