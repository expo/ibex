'use strict';
// Objects of built-in kinds get a name of their own that is also one of what is above them, as a value, a getter or a method, after the same place has read the usual one.
const out = [], word = x => typeof x === 'function' ? x.name || 'fn' : String(x);
const reads = { size: o => o.size, get: o => o.get, has: o => o.has, add: o => o.add, length: o => o.length, byteLength: o => o.byteLength, buffer: o => o.buffer === undefined ? 'none' : typeof o.buffer, flags: o => o.flags, source: o => o.source, global: o => o.global, description: o => o.description, at: o => o.at, getTime: o => o.getTime, name: o => o.name, message: o => o.message, then: o => o.then };
const calls = { size: o => o.size(), get: o => o.get(1), has: o => o.has(1), add: o => o.add(1), at: o => o.at(0), getTime: o => o.getTime() };
const makers = { map: () => new Map([[1, 2]]), texts: () => new Map([['a', 'b']]), set: () => new Set([1]), weak: () => new WeakMap(), bag: () => new WeakSet(), list: () => [1, 2], words: () => ['a'], bytes: () => new Uint8Array(3), floats: () => new Float64Array(2), buffer: () => new ArrayBuffer(8), view: () => new DataView(new ArrayBuffer(8)),
  regex: () => /a/g, date: () => new Date(5), error: () => new TypeError('m'), promise: () => Promise.resolve(1), func: () => function f(a) { return a; }, text: () => new String('xyz'), symbol: () => Object(Symbol('d')), plain: () => ({ size: 3 }) };
const changes = { getter: (o, n) => Object.defineProperty(o, n, { get() { return 'own ' + n; }, configurable: true }), value: (o, n) => Object.defineProperty(o, n, { value: 'own', writable: true, configurable: true }), method: (o, n) => Object.defineProperty(o, n, { value: function mine() { return this === o; }, configurable: true }),
  hidden: (o, n) => Object.defineProperty(o, n, { value: undefined, configurable: true }), put: (o, n) => { o[n] = 'put'; }, above: (o, n) => Object.setPrototypeOf(o, { get [n]() { return 'above'; } }), none: o => Object.setPrototypeOf(o, null) };
const tried = f => { try { return word(f()); } catch (e) { return e.constructor.name; } };
for (const m in makers) for (const c in changes) for (const n in reads) {
  const a = makers[m](), b = makers[m](), l = [tried(() => reads[n](a)), tried(() => reads[n](b))];
  l.push(tried(() => { changes[c](a, n); return 'ok'; }), tried(() => reads[n](a)), tried(() => a[n]), tried(() => reads[n](b)), tried(() => reads[n](a)));
  if (calls[n]) l.push(tried(() => calls[n](a)), tried(() => calls[n](b)));
  l.push(tried(() => delete a[n]), tried(() => reads[n](a)), tried(() => reads[n](makers[m]())));
  out.push(`${m} ${c} ${n}: ${l.join(' ')}`);
}
console.log(out.join('\n'));
