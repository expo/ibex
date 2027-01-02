// Generators in all their states: what they are sent, how they end, and what stands around a yield.
const log = (...a) => console.log(...a.map((x) => typeof x === 'string' ? x : JSON.stringify(x)));
const tried = (f) => { try { return f(); } catch (e) { return e instanceof Error ? e.name : { threw: e }; } };
function* all(a, b = 2, ...c) {
  const got = [];
  try { got.push(yield a); got.push(yield b); got.push(yield c); } catch (e) { got.push('caught ' + e); got.push(yield got.length); } finally { got.push('finally'); yield 'in finally'; }
  return got;
}
for (const way of ['next', 'throw', 'return']) for (let at = 0; at < 6; at++) {
  const g = all(1, undefined, 3, 4), r = [];
  for (let i = 0; i < 7; i++) r.push(tried(() => i === at ? g[way]('w' + i) : g.next('n' + i)));
  log(way, at, r);
}
function* counts(n) { let i = 0, s = 0, t = 1, u = 'u', v = [n]; while (i < n) { s += (yield i) || 0; i++; t *= 2; } return [s, t, u, v]; }
{ const g = counts(1000); let r, k = 0; while (!(r = g.next(k)).done) k += r.value & 3; log('counts', r, k); }
{ let sum = 0; for (let j = 0; j < 300; j++) for (const x of counts(j % 7)) sum += x; log('many short ones', sum); }
{ const g = counts(3); log('itself', tried(() => { const h = (function* () { yield h.next(); })(); return h.next(); }), g.next(), g.return(5), g.next(), tried(() => g.throw(6))); }
{ const l = []; const it = { [Symbol.iterator]() { return this; }, next(x) { l.push('next ' + x + arguments.length); return { value: l.length, done: l.length > 3 }; }, return(x) { l.push('return ' + x + arguments.length); return { value: 'R', done: false }; }, throw(x) { l.push('throw ' + x + arguments.length); return { value: 'T', done: true }; } };
  function* d() { const r = yield* it; yield 'after ' + r; }
  const g = d(); log(g.next('a'), g.next('b'), g.return('c'), g.throw('d'), g.next(), g.next()); log(l); }
{ const l = []; const bare = { [Symbol.iterator]() { return { next() { return { value: 1, done: false }; }, return() { l.push('closed'); return {}; } }; } };
  function* d() { yield* bare; } const g = d(); g.next(); log(tried(() => g.throw('x')), l, g.next()); }
{ const bad = { [Symbol.iterator]() { return { next() { return 5; } }; } }; function* d() { yield* bad; } log(tried(() => d().next())); log(tried(() => { function* e() { yield* 5; } return e().next(); }), tried(() => { function* e() { yield* { [Symbol.iterator]: 1 }; } return e().next(); }), tried(() => { function* e() { yield* { [Symbol.iterator]() { return 1; } }; } return e().next(); })); }
{ function* inner() { try { const x = yield 1; yield x * 2; } finally { yield 'cleanup'; } return 'inner'; } function* outer() { const r = yield* inner(); yield r; const s = yield* inner(); return s; }
  log([...outer()]); const g = outer(); log(g.next(), g.next(21), g.return('stop'), g.next(), g.next()); }
{ class T { constructor(l, v, r) { this.l = l; this.v = v; this.r = r; } *[Symbol.iterator]() { if (this.l) yield* this.l; yield this.v; if (this.r) yield* this.r; } }
  const make = (a, b) => a > b ? null : new T(make(a, (a + b >> 1) - 1), a + b >> 1, make((a + b >> 1) + 1, b)); let s = 0; for (const x of make(1, 200)) s = s * 3 + x | 0; log('tree', s); }
{ function* fib() { let [a, b] = [0, 1]; for (;;) { yield a; [a, b] = [b, a + b]; } } const r = []; for (const x of fib()) { if (x > 500) break; r.push(x); } log(r); }
{ const o = { *m(...a) { yield this === o; yield a; yield arguments.length; }, x: 1 }; log([...o.m(1, 2, 3)], [...o.m.call(o)]); log(tried(() => new o.m())); const p = Object.getPrototypeOf(o.m()); p.extra = 'e'; log(o.m().extra); o.m.prototype = null; log(typeof o.m().next, o.m().extra); }
{ function* v() { let t = 0; for (let i = 0; i < 20; i++) { const x = yield i % 5 === 0 ? 's' + i : i % 3 ? i : i + 0.5; t += typeof x === 'number' ? x : 1000; } return t; } const g = v(); let r = g.next(), l = []; while (!r.done) { l.push(r.value); r = g.next(l.length % 4 ? l.length : 'text'); } log(l, r); }
(async () => {
  const l = [];
  async function* ag(n) { try { for (let i = 0; i < n; i++) l.push(['sent', yield i]); return 'end'; } catch (e) { l.push(['caught', e]); yield 'c'; } finally { l.push('fin'); } }
  const g = ag(3); log(await Promise.all([g.next('a'), g.next('b'), g.return('c'), g.next('d')])); const h = ag(3); log(await h.next(), await h.throw('t'), await h.next(), await h.next()); log(l);
  const s = []; for await (const x of { [Symbol.asyncIterator]() { let n = 0; return { next() { return { value: n, done: n++ > 2 }; }, return() { s.push('closed'); return {}; } }; } }) { s.push(x); if (x === 1) break; } log(s);
  async function* d() { const r = yield* { [Symbol.iterator]() { let n = 0; return { next(x) { return { value: Promise.resolve('p' + n + x), done: n++ > 1 }; } }; } }; return r; } const t = []; const k = d(); for (let i = 0; i < 5; i++) t.push(await k.next('q' + i)); log(t);
  log(await (async () => { try { for await (const x of 5) ; } catch (e) { return e.name; } })(), await (async () => { try { for await (const x of { [Symbol.asyncIterator]() { return 1; } }) ; } catch (e) { return e.name; } })());
  let order = []; const slow = async (n) => { order.push('in' + n); for (let i = 0; i < n; i++) { await null; order.push(n + '.' + i); } return n; }; await Promise.all([slow(3), slow(1), slow(2)]); log(order);
})();
