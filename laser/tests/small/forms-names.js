let seed = 1;
const luck = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff; return (seed >>> 8) % n; };
const one = (l) => l[luck(l.length)];
const any = (x) => x;
let sum = 0, lines = 0;
const S1 = Symbol('one'), S2 = Symbol('two');
const bare = (x) => Array.isArray(x) && !Object.keys(x).some((k) => +k >= 0); // Node is wrong about whether a list without elements is frozen
const show = (x, deep = 2) => {
  if (typeof x === 'number') return Object.is(x, -0) ? '-0' : '' + x;
  if (typeof x === 'string') return JSON.stringify(x);
  if (typeof x === 'bigint') return x + 'n';
  if (typeof x === 'symbol') return x.toString();
  if (typeof x === 'function') return 'fn ' + x.name;
  if (x === null || typeof x !== 'object') return '' + x;
  if (deep === 0) return Array.isArray(x) ? 'list ' + x.length : 'object';
  let s = Array.isArray(x) ? '[' : '{';
  for (const k of Reflect.ownKeys(x)) {
    if (k === 'stack' || k === 'callee') continue;
    const d = Object.getOwnPropertyDescriptor(x, k);
    s += (typeof k === 'symbol' ? k.toString() : k) + (d.writable === false ? '!' : '') + (d.enumerable ? '' : '~') + (d.configurable ? '' : '#') + (d.get || d.set ? '<' + (d.get ? 'g' : '') + (d.set ? 's' : '') + '>' : '') + ':' + show(d.get ? d.get.call(x) : d.value, deep - 1) + ' ';
  }
  if (x instanceof Map || x instanceof Set) for (const e of x) s += show(e, deep - 1) + ' ';
  return s + (bare(x) ? '' : Object.isFrozen(x) ? 'F' : Object.isSealed(x) ? 'S' : Object.isExtensible(x) ? '' : 'N') + (Array.isArray(x) ? ']' : '}');
};
const all = (x) => {
  let s = show(x);
  if (x !== null && typeof x === 'object') {
    s += ' keys ' + Object.keys(x).join() + ' in '; for (const k in x) s += k + ','; s += ' json ' + trying(() => JSON.stringify(x));
    const copy = { ...x }; s += ' copy ' + Object.keys(copy).join() + ' entries ' + show(Object.entries(x), 3);
  }
  return s;
};
const add = (s) => { for (let i = 0; i < s.length; i++) sum = (Math.imul(sum, 31) + s.charCodeAt(i)) | 0; };
const say = (...l) => { const s = l.join(' '); add(s); lines++; for (let i = 0; i < s.length; i += 160) console.log(s.slice(i, i + 160)); };
const trying = (f) => { try { return show(f()); } catch (e) { return e.constructor.name.replace('DOMException', 'Error'); } };
// What the properties of an object are and in which order they come, for everything that lists, copies or leaves out some.
class P { constructor(a) { this.a = a; this.b = 2; if (a % 2) this.c = 3; } get up() { return 1; } }
class Q extends P { #p = 1; d = 4; constructor(a) { super(a); if (a % 3) this.e = a; this.f = [a]; } }
const from = (l) => { const o = {}; for (const k of l) o[k] = 'v' + String(k).length; return o; };
const MAKE = [
  (i) => ({ a: i, b: 2 }), (i) => ({ b: 1, a: i, c: { d: 1 } }), (i) => new P(i), (i) => new Q(i), (i) => { const o = { x: i }; if (i % 2) o.y = 1; if (i % 3) o.z = 2; o.a = 3; return o; }, (i) => { const o = { x: i }; if (i % 3) o.z = 2; if (i % 2) o.y = 1; o.a = 3; return o; },
  () => from(['b', 'a', '10', '2', 'c']), () => from(['1', '0', '4294967294', '4294967295', '01', '-1', '1.5']), (i) => { const o = {}; for (let j = 0; j < 20; j++) o['k' + (j * 7 % 20)] = j + i; return o; }, (i) => { const o = {}; for (let j = 0; j < 9; j++) o[(j * 5 % 9) + i] = j; return o; },
  (i) => ({ [S1]: 1, a: i, [S2]: 2 }), (i) => ({ a: i, get g() { return this.a; }, set s(v) {}, m() {} }), (i) => ({ [Symbol.iterator]: 1, a: i, b: 2 }), (i) => ({ [Symbol.toStringTag]: 'T', a: i }), (i) => ({ [Symbol.hasInstance]: 1, a: i }), (i) => Object.create({ up1: 1, up2: 2 }, { a: { value: i, enumerable: true, writable: true, configurable: true }, hid: { value: 1 } }),
  (i) => Object.assign(Object.create(null), { a: i, z: 1 }), (i) => JSON.parse('{"a":' + i + ',"7":1,"b":{"x":1},"__proto__":5}'), (i) => JSON.parse('{"a":' + i + ',"b":[1],"a":2}'), (i) => [i, , 3], (i) => { const l = [1, 2]; l.name = i; l[-1] = 'neg'; return l; }, () => 'text', (i) => i, () => null, () => undefined, () => true, () => Object('ab'),
  (i) => { const f = function () {}; f.a = i; f.b = 1; return f; }, (i) => { const m = new Map([[1, 2]]); m.a = i; return m; }, (i) => { const e = new Error('m'); e.a = i; return e; }, (i) => new Proxy({ a: i, b: 2, q: 3 }, {}), (i) => new Proxy({ a: i, b: 2 }, { ownKeys: () => ['b', 'a', 'zz'], getOwnPropertyDescriptor: (t, k) => k === 'zz' ? undefined : { value: k + '!', enumerable: true, configurable: true }, get: (t, k) => k + '?' }),
  (i) => new Uint8Array([i, 2]), (i) => { const o = { a: 1, b: i, c: 3 }; delete o.a; o.a = 'back'; return o; }, (i) => { const o = { a: 1, b: i, c: 3 }; delete o.b; return o; }, (i) => { const d = from(['p', 'q', 'r', 's', 't']); delete d.q; d.q = i; delete d.p; return d; }, (i) => Object.freeze({ a: i, b: { c: 1 } }), (i) => Object.freeze(new Q(i)), (i) => Object.freeze(from(['m', 'n', 'a'])), (i) => Object.freeze([i, 2]),
];
const forIn = (v) => { let s = ''; for (const k in v) s += k + ' '; return s; };
const forInCopy = (v, not) => { const to = {}; for (const k in v) if (k !== not && k !== 'q') to[k] = v[k]; return to; };
const forInOwn = (v) => { const to = {}; for (const k in v) if (Object.prototype.hasOwnProperty.call(v, k)) to[k] = v[k]; return to; };
const restA = (v) => { const { a, ...r } = v; return [a, r]; };
const restAB = (v) => { const { a, b, ...r } = v; return r; };
const restKey = (v, k) => { const { [k]: x, ...r } = v; return [x, r]; };
const restS = (v) => { const { [S1]: x, ...r } = v; return r; };
const restArg = ({ b, ...r }) => Object.keys(r).join() + show(b, 0);
const spread = (v) => ({ ...v }), before = (v) => ({ z: 0, a: 'first', ...v }), after = (v) => ({ ...v, a: 'last', n: 1 }), both = (v, w) => ({ ...v, mid: 1, ...w, end: 2 }), numbers = (v) => ({ ...v, 5: 'five', x: 1 });
const typedAll = (o) => { let n = 0; for (const [k, v] of Object.entries(o)) n += k.length + (typeof v === 'number' ? v : 1); return n; };
const readAll = (o) => Object.keys(o).map((k) => k + '=' + show(o[k], 1)).join();
const sumAll = (o) => { let s = ''; for (const k of Object.keys(o)) { s += show(o[k], 0); if (k === 'b') delete o.c; } return s; };
const setAll = (o) => { for (const k in o) o[k] = o[k] + 1; return o; };
const grow = (o) => { let n = 0; for (const k in o) { if (n++ < 3) o['new' + n] = k; } return o; };
const WAYS = [forIn, (v) => forInCopy(v, 'b'), (v) => forInCopy(v, 'zzz'), forInOwn, restA, restAB, (v) => restKey(v, one(['a', 'b', 'k3', '2', 5, 'none'])), restS, restArg, spread, before, after, (v) => both(v, one(MAKE)(luck(9))), numbers, (v) => Object.assign({}, v), (v) => Object.assign({ q: 1, a: 0 }, v, { last: 1 }), typedAll, readAll, sumAll, setAll, grow, (v) => Object.fromEntries(Object.entries(v)), (v) => Object.keys(v), (v) => Object.values(v), (v) => Object.getOwnPropertyNames(v), (v) => Object.getOwnPropertySymbols(v), (v) => Object.getOwnPropertyDescriptors(v), (v) => structuredClone({ v }).v, (v) => JSON.stringify(v), (v) => JSON.stringify(v, null, 1), (v) => JSON.stringify(v, ['a', 'b', '2'])];
for (let w = 0; w < WAYS.length; w++) { let s = ''; for (let m = 0; m < MAKE.length; m++) for (let i = 0; i < 3; i++) s += trying(() => WAYS[w](MAKE[m](i))) + ';'; say(w, s); }
for (let round = 0; round < 1500; round++) { const v = one(MAKE)(luck(30)); for (let k = 0; k < 4; k++) add(trying(() => WAYS[luck(WAYS.length)](v))); if (round % 100 === 99) say(round, sum); }
// The same when what everything inherits from has something that shows up.
Object.prototype.shown = 'above'; say(forIn({ a: 1 }), forIn([1]), show(forInCopy(new P(1), 'a'), 1), show(restA(new P(3)), 2), Object.keys({ a: 1 }).join()); delete Object.prototype.shown; say(forIn({ a: 1 }), show(forInCopy({ a: 1, b: 2 }, 'a')));
P.prototype.also = 1; say(forIn(new P(1)), forIn(new Q(2)), forIn({ b: 1 }), show(forInOwn(new Q(1)), 1)); Object.defineProperty(Object.prototype, 'fixed', { value: 1, writable: false, configurable: true }); say(trying(() => forInCopy({ fixed: 2, a: 1 }, 'b')), show({ ...{ fixed: 3 } }), show(Object.keys(JSON.parse('{"fixed":4}')))); delete Object.prototype.fixed;
let shared = Object.keys({ one: 1, two: 2 }); shared.push('three'); say(Object.keys({ one: 1, two: 2 }).join(), shared.join()); const twice = () => Object.keys(new P(2)); twice().length = 0; say(twice().join());
