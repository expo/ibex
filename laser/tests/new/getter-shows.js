// Getters and setters that hide, show, add or remove what comes later while the properties of an object are gone through.
function make(change) {
  const o = { get first() { if (change === 'delete') delete this.second; if (change === 'hide') Object.defineProperty(this, 'second', { enumerable: false }); if (change === 'show') Object.defineProperty(this, 'second', { enumerable: true }); if (change === 'add') this.extra = 44; return 11; }, second: 22, last: 33 };
  if (change === 'show') Object.defineProperty(o, 'second', { enumerable: false });
  return o;
}
for (const change of ['keep', 'delete', 'hide', 'show', 'add']) {
  const p = (x) => console.log(change, JSON.stringify(x));
  p(Object.keys(make(change))); p(Object.values(make(change))); p(Object.entries(make(change))); p({ ...make(change) }); p({ a: 0, ...make(change), z: 9 }); p(Object.assign({}, make(change))); p(make(change));
  const { last, ...rest } = make(change); p(rest);
  const seen = []; for (const k in make(change)) seen.push(k); p(seen);
  const from = make(change), names = []; for (const k in from) { names.push(k); from[k]; } p(names);
}
for (const hide of [true, false]) {
  const from = { first: 1, second: 2, last: 3 }; Object.defineProperty(from, 'second', { enumerable: hide });
  const to = { set first(v) { Object.defineProperty(from, 'second', { enumerable: !hide }); } }; Object.assign(to, from); console.log(hide, JSON.stringify(to), Object.keys(to).join());
}
const s = Symbol('s'), t = Symbol('t');
for (const show of [true, false]) {
  const v = () => { const v = { get first() { Object.defineProperty(this, s, { enumerable: show }); return 1; }, last: 3, [t]: 5 }; Object.defineProperty(v, s, { configurable: true, enumerable: !show, value: 42 }); return v; };
  const a = { ...v() }, b = Object.assign({}, v()), { last, ...c } = v(), { [t]: five, ...d } = v();
  for (const x of [a, b, c, d]) console.log(show, x.first, x.last, x[s], x[t], Object.keys(x).join(), Object.getOwnPropertySymbols(x).map(String).join());
  console.log(five, last, JSON.stringify(Object.entries(v())));
}
class P { constructor(hide) { this.a = 1; this.b = 2; Object.defineProperty(this, 'c', { get() { if (hide) Object.defineProperty(this, 'd', { enumerable: false, value: 4 }); return 3; }, enumerable: true }); this.d = 4; } get e() { return 5; } }
for (const h of [false, true]) { console.log(JSON.stringify({ ...new P(h) }), JSON.stringify(Object.assign({}, new P(h))), Object.values(new P(h)).join()); const { a, ...r } = new P(h); console.log(a, JSON.stringify(r)); }
const list = [1, 2, 3]; Object.defineProperty(list, 1, { get() { Object.defineProperty(list, 2, { enumerable: false }); return 'x'; }, enumerable: true, configurable: true }); list.more = 7; console.log(JSON.stringify({ ...list }), Object.keys(list).join());
const sizes = { get a() { Object.defineProperty(this, 'b', { enumerable: false }); return { value: 1, enumerable: true }; }, b: { value: 2, enumerable: true }, c: { value: 3, enumerable: true } }; console.log(JSON.stringify(Object.defineProperties({}, sizes)));
console.log(JSON.stringify({ ...'text' }), JSON.stringify({ ...[5, , 6] }), JSON.stringify({ ...null, ...5, ...new Uint8Array(3), ...(() => 1) }), JSON.stringify({ ...new String('ab') }));
const seen = []; const px = new Proxy({ a: 1, b: 2, c: 3 }, { ownKeys(t) { seen.push('keys'); return Reflect.ownKeys(t); }, getOwnPropertyDescriptor(t, k) { seen.push('own ' + String(k)); return Reflect.getOwnPropertyDescriptor(t, k); }, get(t, k) { seen.push('get ' + String(k)); if (k === 'a') Object.defineProperty(t, 'b', { enumerable: false }); return t[k]; } });
console.log(JSON.stringify({ ...px }), seen.join());
