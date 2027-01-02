// What has to be held, each time with nobody else who has it: objects that only a getter gave, receivers of getters that come from bind(), what is thrown into an iterator, constructors
// whose parent gives another object.
const junk = [];
function churn(n = 120) { let last; for (let i = 0; i < n; i++) { last = { i, s: 'x' + i, a: [i, i + 1] }; junk[i & 63] = last; } return last; }
const log = (...a) => console.log(...a);

{ // `this` of a getter that is only found through another one: the outer object is gone as soon as the inner one is found
  function access(key) { return this[key]; }
  const inner = (k) => ({ v: 'in' + k, w: { deep: 'er' + k }, get q() { const w = this.w; churn(); return this.v + w.deep + this.w.deep; } });
  const outer = (k) => Object.defineProperty({}, 'g', { get: access.bind(inner(k), 'q') });
  const twice = (k) => Object.defineProperty({}, 'g', { get: access.bind(Object.defineProperty({}, 'h', { get: access.bind(inner(k), 'q') }), 'h') });
  let s = ''; for (let k = 0; k < 6; k++) s += outer(k).g + twice(k).g; log(1, s);
}
{ // an own getter of an object that nobody has, which looks at what its function has caught
  const make = (k) => { const mine = { tag: 'tag' + k }; return Object.defineProperty({ v: 'v' + k }, 'g', { configurable: true, get() { delete this.g; churn(); return mine.tag + this.v; } }); };
  let s = ''; for (let k = 0; k < 6; k++) s += make(k).g; log(2, s);
}
// iterators whose `return` and `throw` come from a getter that knows nothing of them
const asked = [];
const source = (k, sync) => {
  const give = (x) => sync ? x : Promise.resolve(x);
  const it = { v: 'it' + k, n: 0, next() { churn(); return give({ value: this.v + this.n++, done: false }); } };
  const back = function (x) { asked.push(this.v); churn(); return give({ value: (x ? x.v : 'nothing') + this.v, done: true }); };
  for (const m of ['return', 'throw']) Object.defineProperty(it, m, { get: (() => { churn(); return back; }).bind(null) });
  return it;
};
const open = (k, sync) => { const o = { k: { v: k } }, how = function () { churn(); return source(this.k.v, sync); }; return Object.defineProperty(o, sync ? Symbol.iterator : Symbol.asyncIterator, { get: (() => { churn(); return how; }).bind(null) }); };
function* over(k) { return yield* open(k, true); }
{ let s = ''; for (const m of ['return', 'throw']) for (let k = 0; k < 3; k++) { const i = over(k); s += i.next().value; s += i[m]({ v: 'x' + k }).value; } log(3, s, asked.splice(0).join()); }
async function first(k, sync) { for await (const x of open(k, sync)) return x; }
async function left(k, sync) { let r = ''; for await (const x of open(k, sync)) { r += x; if (r.length > 10) break; } return r; }
async function* through(k, sync) { return yield* open(k, sync); }
// one that says only after a while that it has no asynchronous iterator, or none at all: then it is needed once more
const slow = (k, give) => ({ k: { v: 'late' + k }, get [Symbol.asyncIterator]() { churn(); return undefined; }, get [Symbol.iterator]() { churn(); const o = this.k; return give ? () => source(o.v, true) : undefined; } });
async function* thinks(k, give) { return yield* slow(k, give); }
(async () => {
  for (const sync of [false, true]) {
    let s = ''; for (let k = 0; k < 3; k++) s += await first(k, sync) + await left(k, sync); log(4, s, asked.splice(0).join());
    s = ''; for (const m of ['return', 'throw']) for (let k = 0; k < 3; k++) { const i = through(k, sync); s += (await i.next()).value; const r = i[m]({ v: 'x' + k }); churn(); s += (await r).value + ' '; } log(5, s, asked.splice(0).join());
  }
  let s = ''; for (let k = 0; k < 6; k++) { const i = thinks(k, k % 3 < 2); try { s += (await i.next()).value + (await i.return({ v: 'x' + k })).value + ' '; } catch (e) { s += e.name + ' '; } } log(8, s, asked.splice(0).join());
})();
{ // a parent that gives another object, and a constructor that compiled code gives up behind `super(…)`
  class A { constructor(o) { this.v = o.v; if (o.give) return { made: 'm' + o.v }; } }
  class B extends A { constructor(o) { super(o); this.d = o.w.x + 1; churn(20); this.e = this.d + o.last; } }
  class C extends B { constructor(o) { super(o); churn(20); this.f = o.last * 2; this.g = [this.f]; } }
  const usual = { v: 1, w: { x: 2 }, last: 3, give: false }; let n = 0;
  for (let i = 0; i < 80; i++) n += new B(usual).e + new C(usual).f; log(6, n);
  for (const o of [{ v: 1, w: { x: 'b' }, last: 7.5, give: true }, { v: 2, w: { x: 0.5 }, last: 'z', give: true }, { v: 3, w: { get x() { churn(20); return 8; } }, last: { valueOf() { churn(20); return 7; } }, give: true }, { v: 4, w: { x: 5 }, last: undefined, give: true }, { v: 'five', w: { x: null }, last: true, give: true }]) log(7, JSON.stringify([new B(o), new C(o), new B(o) instanceof B]));
}
