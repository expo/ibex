// What has to be held while something of the program runs. Each function drops the last reference to something that is still needed, and then makes a lot of new objects.
const junk = [];
function churn(n = 400) { let last; for (let i = 0; i < n; i++) { last = { i, s: 'x' + i, a: [i, i + 1] }; junk[i & 63] = last; } return last; }
const log = (...a) => console.log(...a);

{ // a function that takes itself away, and its arguments
  const o = { f(a, b) { delete o.f; churn(); return a.v + b.v + arguments[1].v; } };
  log(1, o.f({ v: 'a' + 1 }, { v: 'b' + 2 }));
}
{ // a getter that deletes itself, plain and bound, bound twice
  const o = { get g() { delete o.g; churn(); return [this === o, 'gone' + churn(3).i]; } };
  log(2, o.g, o.g);
  const make = () => Object.defineProperty({}, 'g', { configurable: true, get: function (a, b) { delete p.g; churn(); return a.v + b.v + this.v; }.bind({ v: 't' + 1 }, { v: 'x' + 1 }).bind({ v: 'no' }, { v: 'y' + 1 }) });
  let p = make();
  log(3, p.g, p.g);
}
{ // the object of a constructor, which nobody else has
  class A { constructor(x) { churn(); this.x = x; churn(); this.y = { x }; } }
  class B extends A { constructor(x) { super({ v: x + 'b' }); churn(); this.z = 1; } }
  log(4, JSON.stringify(new B('q' + 1)), JSON.stringify(new A({ k: 'w' + 1 })));
  function F(x) { this.a = { x }; churn(); this.b = 2; }
  log(5, JSON.stringify(new F('e' + 1)), JSON.stringify(Reflect.construct(F, ['r' + 1], B)));
  const G = function (x) { this.q = [x]; churn(); this.r = [x, x]; };
  log(6, JSON.stringify(new G('t' + 1)));
}
{ // a prototype that a getter gives, and a class that changes its prototype while it is constructed
  const nt = function () { }.bind();
  Object.defineProperty(nt, 'prototype', { get() { churn(); return { from: 'getter' + 1, get way() { return this.x; } }; } });
  function F(x) { churn(); this.x = x; }
  const o = Reflect.construct(F, ['x' + 2], nt); churn();
  log(7, o.from, o.way, Object.keys(o).join());
  for (const C of [Array, Map, Date, Error, Object, Promise, RegExp, Uint8Array, Boolean]) { const q = Reflect.construct(C, C === Promise ? [() => { churn(); }] : [], nt); churn(); log(8, C.name, q.from, Object.getPrototypeOf(q) !== C.prototype); }
}
{ // instanceof, with a prototype that only a getter has
  function F() { }
  const B = F.bind();
  const D = new Proxy(F, { get(t, k) { churn(); return k === 'prototype' ? { made: 1 } : t[k]; }, });
  const o = Object.create({}, {});
  const P = new Proxy(o, { getPrototypeOf() { churn(); return null; } });
  log(9, P instanceof D, P instanceof B, o instanceof D);
}
{ // the arguments of a bound function, a lot of them, and those that a spread makes
  const f = (function (...a) { churn(); return a.length + ':' + a[0].v + a[a.length - 1].v; }).bind(null, { v: 'one' + 1 });
  log(10, f(...Array.from({ length: 300 }, (_, i) => ({ v: 'v' + i }))));
  const it = { *[Symbol.iterator]() { for (let i = 0; i < 40; i++) { churn(50); yield { v: 'i' + i }; } } };
  log(11, f(...it), Reflect.apply(f, null, { length: 3, get 0() { churn(); return { v: 'g0' }; }, get 1() { churn(); return { v: 'g1' }; }, get 2() { churn(); return { v: 'g2' }; } }));
}
{ // yield* and for await: the iterator, its next, and what is sent
  const inner = () => { let n = 0; return { [Symbol.iterator]() { const it = { get next() { churn(); delete it.next; return (x) => { churn(); return { value: x && x.v ? x.v + n : 'n' + n, done: n++ > 3 }; }; }, get return() { churn(); return (x) => { churn(); return { value: { r: x.v }, done: true }; }; }, get throw() { churn(); return (x) => { churn(); return { value: 'thrown' + x.v, done: false }; }; } }; return it; } }; };
  function* g() { const r = yield* inner(); return { got: r }; }
  let i = g(); const seen = [];
  for (let k = 0; k < 6; k++) seen.push(JSON.stringify(i.next({ v: 's' + k })));
  i = g(); seen.push(JSON.stringify(i.next())); seen.push(JSON.stringify(i.throw({ v: 't' + 1 }))); seen.push(JSON.stringify(i.return({ v: 'r' + 1 }))); seen.push(JSON.stringify(i.next()));
  log(12, seen.join(' '));
}
{ // a method that is read from an object which loses it
  const o = { get m() { churn(); return function (a) { churn(); return a.v + this.k; }; }, k: 'k' + 1 };
  log(13, o.m({ v: 'z' + 1 }), o['m']({ v: 'z' + 2 }), o?.m?.({ v: 'z' + 3 }));
}
{ // callbacks of the built-in functions, with a list that is emptied meanwhile
  const a = Array.from({ length: 50 }, (_, i) => ({ v: i }));
  log(14, a.map((x, i, l) => { l.length = 25; churn(30); return x && x.v; }).filter((x) => x !== undefined).length);
  const b = Array.from({ length: 30 }, (_, i) => ({ v: (i * 7) % 30 }));
  log(15, b.sort((x, y) => { b.length = 0; churn(20); return x.v - y.v; }).map((x) => x.v).join());
  log(16, 'a-b-c'.replace(/\w/g, (m, i, s) => { churn(); return { toString() { churn(); return m + i + s.length; } }; }));
  const m = new Map([[1, { v: 1 }], [2, { v: 2 }], [3, { v: 3 }]]);
  const ks = []; m.forEach((x, k) => { m.clear(); churn(); ks.push(x.v + k); }); log(17, ks.join());
}
{ // valueOf and Symbol.toPrimitive that give new texts
  const o = { get [Symbol.toPrimitive]() { delete o[Symbol.toPrimitive]; churn(); return (h) => { churn(); return h + '!' + 1; }; }, toString() { churn(); return 'later' + 1; } };
  log(18, `${o}`, `${o}`, 1 + { valueOf() { churn(); return 'val' + 1; } });
}
{ // super.x and super.m() on a home whose prototype changes
  const p1 = { m() { churn(); return 'p1' + this.k; }, get g() { Object.setPrototypeOf(o, p2); churn(); return 'g1' + this.k; } }, p2 = { m() { return 'p2' + this.k; }, g: 'g2' };
  const o = { __proto__: p1, k: 'k' + 2, m() { return super.m() + super.g + super.m() + super.g; } };
  log(19, o.m());
  class A { static s() { return this.name; } get v() { return churn(3).s; } }
  class B extends A { static s() { return super.s() + '!'; } get v() { return super.v + '?'; } t() { super.w = { set: 1 }; churn(); return this.w.set; } }
  log(20, B.s(), new B().v, new B().t());
}
{ // jobs, and async functions that wait while everything is thrown away
  const wait = () => new Promise((r) => setTimeout(r, 0));
  async function f(x) { const y = { v: x.v + 1 }; await wait(); churn(); const z = await { then(r) { churn(); r({ v: 'then' + y.v }); } }; try { await Promise.reject({ v: 'no' + 1 }); } catch (e) { churn(); return z.v + e.v; } finally { await wait(); churn(); } }
  async function* g(n) { for (let i = 0; i < n; i++) { const o = { v: 'ag' + i }; await wait(); churn(50); yield o; } }
  (async () => {
    log(21, await Promise.all([f({ v: 1 }), f({ v: 2 })]));
    const l = []; for await (const x of g(4)) { churn(50); l.push(x.v); } log(22, l.join());
    const m = []; for await (const x of [f({ v: 5 }), { v: 'plain' }, 3]) { churn(50); m.push(x.v || x); } log(23, m.join());
    async function* h() { return yield* g(3); }
    const n = []; for await (const x of h()) n.push(x.v); log(24, n.join());
  })();
}
