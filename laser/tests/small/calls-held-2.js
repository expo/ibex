// More of what has to be held. Here the only other reference goes away because a getter comes from bind(), so that nobody has the object as `this`, or because a trap makes many new objects.
const junk = [];
function churn(n = 300) { let last; for (let i = 0; i < n; i++) { last = { i, s: 'x' + i, a: [i, i + 1] }; junk[i & 63] = last; } return last; }
const log = (...a) => console.log(...a);

{ // instanceof: a prototype that only the getter has, and then five hundred new objects above the one that is asked for. One of them may not be taken for it
  const f = () => { }; Object.defineProperty(f, 'prototype', { get() { return Object.create(null); } });
  const above = () => { churn(); let o = null; for (let i = 0; i < 500; i++) { o = Object.create(o); if (i % 100 === 0) churn(20); } return o; };
  const x = new Proxy({}, { getPrototypeOf: above }); let n = 0;
  for (let i = 0; i < 8; i++) n += x instanceof f;
  log(1, n);
}
// An iterator that nobody has while its `next` is asked for.
const step = function () { churn(40); return { value: this.v + this.n, done: this.n++ > 2 }; }, laterStep = function () { churn(40); return Promise.resolve({ value: this.v + this.n, done: this.n++ > 2 }); };
const getStep = (() => { churn(); return step; }).bind(null), getLater = (() => { churn(); return laterStep; }).bind(null);
const make = (k, get) => Object.defineProperty({ v: 'it' + k, n: 0 }, 'next', { get });
{
  function* g(k) { return (yield* { [Symbol.iterator]() { return make(k, getStep); } }) + '!'; }
  const seen = []; for (let k = 0; k < 3; k++) { const i = g(k); for (let r; !(r = i.next()).done;) seen.push(r.value); } log(2, seen.join());
  const i = g(7); for (let k = 0; k < 5; k++) log(2, JSON.stringify(i.next()));
  log(3, [...{ [Symbol.iterator]() { return make(3, getStep); } }].join());
}
{ // return and throw of an iterator: the method that a getter gives is new, and so is what it is handed
  const back = function (k) { return { value: 'gone' + k, done: false }; };
  const it = () => { const o = make(4, getStep); for (const m of ['return', 'throw']) Object.defineProperty(o, m, { get: (() => { churn(); const mine = { m: m + 1 }; return function (x) { churn(); return { value: mine.m + x.v + this.v, done: m === 'return' }; }; }).bind(null) }); return o; };
  function* g() { try { return yield* { [Symbol.iterator]: it }; } finally { churn(); } }
  let i = g(); i.next(); log(4, JSON.stringify(i.throw({ v: 'a' + 1 })), JSON.stringify(i.return({ v: 'b' + 1 })), JSON.stringify(i.next()), JSON.stringify(back(1)));
}
{ // getters and setters that go away while they run, asked by compiled code
  const o = { v: 'o' + 1 };
  const put = () => Object.defineProperty(o, 'g', { configurable: true, get() { delete o.g; churn(); return { was: this.v }; } });
  const all = []; for (let k = 0; k < 4; k++) { put(); all.push(o.g.was, typeof o.g); } log(5, all.join());
  const once = () => Object.defineProperty({ v: 'new' + 1 }, 'g', { get: function (a) { churn(); return a.v + this.w; }.bind({ w: 'self' + 1 }, { v: 'arg' + 1 }) });
  log(6, once().g, once().g, once()['g']);
}
{ // constructors, where nobody but the engine has the new object
  function Old(n) { churn(); this.n = n; churn(); this.m = [n]; } Old.prototype.size = function () { return this.n + this.m[0]; };
  class T extends Old { constructor(n) { super(n + 'o'); churn(); this.t = n; } }
  const Bound = Old.bind(null, 'b' + 1), Far = new Proxy(Old, {}); class U extends Far { }
  log(7, JSON.stringify([new Old('p' + 1), new T('q' + 1), new Bound(), new Far('r' + 1), new U('s' + 1), Reflect.construct(Old, ['t' + 1], T), Reflect.construct(Old, ['u' + 1], class extends Array { })]));
  class A { #p = 'p' + 1; constructor(x) { churn(); this.x = x; } p() { return this.#p + this.x; } } class B extends A { constructor(x) { super(x + 1); churn(); } }
  log(8, new A('v').p(), new B('w').p(), Reflect.construct(A, ['y'], B).p(), Reflect.construct(A, ['z'], Old).x);
}
// what is sent to a generator, and what a promise gives to an async function that waits
function* takes() { let s = ''; for (let k = 0; k < 3; k++) { const x = yield churn(20).s; churn(); s += x.v; } return s; }
{ const g = takes(); g.next(); for (let k = 0; k < 2; k++) log(9, g.next({ v: 's' + k }).value); log(9, g.next({ v: 'last' + 1 }).value); }
(async () => {
  async function* g(k, how) { return (yield* { [how]() { return make(k, how === Symbol.iterator ? getStep : getLater); } }) + '!'; }
  for (const how of [Symbol.asyncIterator, Symbol.iterator]) {
    const seen = []; const i = g(5, how); for (let r; !(r = await i.next()).done;) { churn(); seen.push(r.value); } log(10, seen.join());
    const more = []; for await (const x of { [how]() { return make(6, how === Symbol.iterator ? getStep : getLater); } }) { churn(); more.push(x); } log(11, more.join());
  }
  let s = ''; for (let k = 0; k < 5; k++) { const x = await new Promise((r) => setTimeout(() => { r({ v: 'late' + k }); churn(); }, 0)); churn(); s += x.v; } log(12, s);
})();
