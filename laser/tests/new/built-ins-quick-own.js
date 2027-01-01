// What the interpreter does without a call, with arguments that are not the usual ones. Each many times, so that all paths run.
const out = [];
const show = x => Object.is(x, -0) ? '-0' : typeof x === 'string' ? JSON.stringify(x) : String(x);
const nums = [0, -0, 0.5, -0.5, 1, 1.5, 2.9999, -1, -1.5, 3, 4, 1e10, -1e10, NaN, Infinity, -Infinity, 2 ** 31, 2 ** 32, 4503599627370495.5, 0.49999999999999994, 2 ** 53];
for (let turn = 0; turn < 3; turn++) {
  const l = [];
  for (const s of ['abcd', 'ab\u0416d', '']) for (const n of nums) l.push(show(s.charAt(n)), show(s.charCodeAt(n)));
  l.push(show('abc'.charAt()), show('abc'.charAt(undefined)), show('abc'.charAt('1')), show('abc'.charAt(null)), show('abc'.charAt(1, 2)));
  for (const n of nums) l.push(show(Math.round(n)), show(Math.floor(n)), show(Math.clz32(n)), show(Number.isSafeInteger(n)), show(Math.abs(n)));
  for (const a of nums) for (const b of nums) l.push(show(Math.min(a, b)), show(Math.max(a, b)), show(Math.min(a, b, 1)), show(Math.max(1, a, b)));
  l.push(show(Math.min(1)), show(Math.min()), show(Math.max()), show(Math.min('2', 3)), show(Math.floor('2.5')), show(Math.round()), show(Math.clz32()));
  out.push(l.join(' '));
}
console.log(out[0]); console.log(out.every(x => x === out[0]));
// Maps and sets: every kind of key, before and after they grow, and with holes.
function maps(n) {
  const m = new Map(), s = new Set(), keys = [], o = {};
  for (let i = 0; i < n; i++) keys.push(i, -i, i + 0.5, 'k' + i, '\u0416' + i, 'a long name that takes several words ' + i, i % 2 === 0, null, undefined, NaN, BigInt(i), o);
  let sum = 0;
  for (const k of keys) { if (!m.has(k)) m.set(k, sum++); m.set(k, m.get(k) + 1); s.add(k); if (!s.has(k)) return 'lost'; }
  for (let i = 0; i < n; i += 3) { m.delete('k' + i); s.delete(i); }
  for (const k of keys) { sum += (m.get(k) ?? 1000) + (s.has(k) ? 1 : 0) + (m.has(k) ? 2 : 0); }
  for (let i = 0; i < n; i += 3) m.set('k' + i, i);
  return [sum, m.size, s.size, m.get(-0), m.get(0), [...m.keys()].slice(-3).map(String), m.set(-0, 'zero') === m, Object.is([...m.keys()][0], 0), m.get(), s.has()].join();
}
for (const n of [1, 2, 5, 9, 40, 300]) console.log(maps(n));
const empty = new Map(); empty.set('', 1); console.log(empty.get(''), empty.has(''), empty.get('x'), new Map().set(-0, 1).keys().next().value);
// call and apply, with too many and too few arguments, without `this`, with holes, and with what is no list.
function f(a, b, ...c) { return [this === undefined ? 'none' : typeof this, a, b, c.length, arguments.length].join(); }
function many(a) { let s = 0; for (let i = 0; i < arguments.length; i++) s += arguments[i] ?? 100; return s + (a ?? 0); }
function two(a, b) { return a + b; }
class C { static s(x) { return [this === C, x].join(); } }
for (let turn = 0; turn < 3; turn++) {
  const l = [f.call(), f.call(1), f.call('x', 1, 2, 3, 4), f.call(null, 1), f.apply(), f.apply(2), f.apply({}, [1]), f.apply(3, [1, 2, 3, 4, 5]), f.apply(4, null), f.apply(5, undefined), f.apply(6, { length: 2, 0: 'p' }), f.apply(7, [, 1, ,])];
  l.push(two.call(0, 1, 2, 3, 4, 5, 6, 7, 8, 9), two.call(0, 1), two.apply(0, [1, 2, 3, 4, 5, 6, 7, 8]), many.apply(0, Array.from({ length: 3000 }, (_, i) => i)), many.apply(0, [, 1, ,]), C.s.call(C, 1), C.s.apply(null, [2]), Math.max.call(null, 1, 5), Math.max.apply(null, [1, 9, 3]));
  for (const bad of [() => f.apply(1, 5), () => C.call({}), () => (() => 1).call.call(1)]) try { l.push(bad()) } catch (e) { l.push(e.constructor.name) }
  if (turn !== 1) console.log(l.join(' | '));
}
function deep(n) { return n === 0 ? 0 : 1 + deep.call(null, n - 1); }
console.log(deep(5000)); try { (function r() { r.call(null); r.apply(null, []) })() } catch (e) { console.log(e instanceof RangeError) }
function* g(a, b) { yield a; yield b; } console.log([...g.call(null, 1, 2)].join(), [...g.apply(null, [3, 4])].join());
(async function (a) { console.log('async', await a) }).call(null, Promise.resolve(5));
// hasOwnProperty
const has = Object.prototype.hasOwnProperty, below = Object.create({ up: 1 }, { hid: { value: 1 }, get: { get() { throw 1 } } }), sym = Symbol('s');
const things = [{ a: 1 }, { a: undefined, 7: 1 }, [1, , 2], below, 'text', function a() {}, { [sym]: 1 }, new Map(), Object.create(null), new Proxy({ a: 1 }, {})];
for (let turn = 0; turn < 3; turn++) { const l = []; for (const t of things) for (const k of ['a', 'up', 'hid', 'get', '7', '0', '1', 'length', 'name', '', sym, 7, 'toString']) l.push(has.call(t, k) ? 1 : 0); if (turn !== 1) console.log(l.join('')); }
for (const t of [null, undefined]) try { has.call(t, 'a') } catch (e) { console.log(e.constructor.name) }
// push with two, bytes of a view
const p = []; for (let i = 0; i < 100; i++) p.push(i, -i); console.log(p.length, p.push(1, 2, 3), p.at(-1), p.at(-0.5), p.at(1.9), p.at(-1.9), p.at(NaN), p.at(1e9));
const fz = Object.freeze([1]); try { fz.push(1, 2) } catch (e) { console.log(e.constructor.name) }
const v = new DataView(new ArrayBuffer(4)); for (const n of [1, -1, 256, 1.9, NaN, 1e12, '7', undefined]) { v.setUint8(1, n); console.log(v.getUint8(1), v.setUint8(0, n)); }
for (const at of [4, -1, 1.5, 9]) try { v.setUint8(at, 3); console.log(v.getUint8(1)) } catch (e) { console.log(e.constructor.name) }
for (const T of [Int8Array, Uint8ClampedArray, Int16Array, Uint32Array, Float32Array, Float64Array, BigInt64Array]) console.log(new T(5).byteLength, new T(5).length);
