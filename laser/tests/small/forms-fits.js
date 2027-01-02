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
// Values of every kind at places that expect others: numbers at their edges, texts, objects of other classes, in lists, maps, sets, pairs, typed arrays, captured variables and globals.
class P { constructor(a) { this.n = a; this.t = 't'; this.o = null; this.l = [1, 2]; this.f = 0.5; this.yes = true; } }
class Q { constructor(a) { this.n = a; this.p = new P(a); } }
const EDGE = [0, -0, 1, -1, 0.5, NaN, Infinity, -Infinity, 2 ** 31 - 1, 2 ** 31, -(2 ** 31), -(2 ** 31) - 1, 2 ** 32 - 1, 2 ** 32, 2 ** 53, 2 ** 53 + 2, -(2 ** 53), 1e300, 5e-324, 255, 256, '', 'text', 'ж', 'a longer text that goes on and on and on', true, false, null, undefined, 5n, S1, [], [1], {}, Object.assign(() => 1, { toString: () => 'f' }), new P(1), new Q(2), new Map(), new Date(0)];
const wide = EDGE.map((x) => any(x));
const ints = () => { const l = []; for (let i = 0; i < 6; i++) l.push(i); return l; }, floats = () => [0.5, 1.5, 2.5], strs = () => ['a', 'b', 'c'], bools = () => [true, false], objs = () => [new P(1), new P(2)], lists = () => [[1], [2, 3]], pairs = () => [['a', 1], ['b', 2]], maybes = () => [1, null, 3], recs = () => [{ x: 1, y: 'a' }, { x: 2, y: 'b' }];
const total = (l) => { let s = 0; for (let i = 0; i < l.length; i++) s += l[i]; return s; }, joined = (l) => { let s = ''; for (const x of l) s += show(x, 1); return s; };
for (const v of wide) {
  let s = ''; for (const make of [ints, floats, strs, bools, objs, lists, pairs, maybes, recs]) { const a = make(), b = make(), c = make(); a[1] = v; b.push(v); c[c.length + 1] = v; s += show(a, 2) + show(b, 1) + show(c, 1) + joined(a) + joined(c) + show(make().concat([v]), 1) + show([...make(), v], 1) + show(make().map((x, i) => i === 1 ? v : x), 1) + show(make().fill(v, 0, 1), 1) + show(make().with(0, v), 1) + make().indexOf(v) + make().includes(v); }
  for (const k of ['n', 't', 'o', 'l', 'f', 'yes']) { const p = new P(3), q = new Q(3); p[k] = v; q.p[k] = v; q.p = k === 'o' ? v : q.p; s += show(p) + show(q) + show(p[k] === v) + JSON.stringify(typeof v === 'bigint' ? 0 : p); }
  add(s + trying(() => total([1, 2, v])) + trying(() => total([v, 0.5]))); say(show(v, 1), sum);
}
const M1 = () => new Map([[1, 'a'], [2, 'b']]), M2 = () => new Map([['x', new P(1)]]), S_ = () => new Set(['p', 'q']), S2_ = () => new Set([1, 2]);
for (const v of wide) { const l = [M1(), M2(), S_(), S2_()]; l[0].set(v, 'new').set(3, v); l[1].set(v, v); l[2].add(v).add(v); l[3].add(v); l[3].delete(1); say(show(l, 2), l.map((m) => m.has(v) + '' + m.size).join(), show(l[0].get(v), 1), show([...l[1].keys()].length)); }
const typed = [Uint8Array, Int32Array, Float64Array, Float32Array, Uint32Array, Uint8ClampedArray, Int16Array].map((T) => new T(4)); for (const v of wide) { if (typeof v === 'symbol' || typeof v === 'bigint') continue; for (const t of typed) { t[1] = v; t[9] = v; add(t.join()); } } say('typed', sum); for (const t of typed) { t.name = 'x'; t[-1] = 1; t['1.5'] = 2; delete t.name; t[S1] = 5; add(Object.keys(t).join() + show(t) + t.length + t.subarray(1).join()); } say('typed', sum);
// Captured and global variables that change what they are.
let g1 = 1, g2 = 'text', g3 = new P(1), g4 = [1, 2]; const readG = () => show(g1) + show(g2) + show(g3, 1) + show(g4, 1); const setters = [(v) => { g1 = v; }, (v) => { g2 = v; }, (v) => { g3 = v; }, (v) => { g4 = v; }];
for (const v of wide) { let c = 0, d = 'x'; const get = () => show(c, 1) + show(d, 1), inc = () => { c = v; d = v; }; const before = get(); inc(); add(before + get() + readG()); one(setters)(v); add(readG()); } say('variables', sum);
const adders = wide.map((v, i) => (x) => { try { return show(v) + show(x + v); } catch (e) { return e.constructor.name; } }); let s = ''; for (const f of adders) s += f(1) + f('q'); say(s.length, s);
const make = (v) => ({ v, add: (w) => make(w), get: () => v, twice: () => [v, v] }); s = ''; for (const v of wide) s += show(make(1).add(v).get(), 1) + show(make(v).twice(), 1); say(s);
// What built-in functions make at places that expect something.
const E = [() => JSON.parse('[1,2,3]'), () => JSON.parse('[1,"2",null]'), () => JSON.parse('{"n":1}'), () => 'a,b'.split(','), () => ''.split(''), () => Array.from({ length: 3 }), () => Array.from('abc'), () => Array.from([1, 2], (x) => x * 2), () => Object.entries({ a: 1, b: 'x' }), () => 'aXbX'.matchAll(/X/g).next(), () => /(?<y>a)(b)?/.exec('ab'), () => new Array(3), () => Array.of(1, 'a'), () => [3, 1, 2].sort(), () => [1, [2, [3]]].flat(Infinity), () => Object.groupBy([1, 2, 3], (x) => x % 2 ? 'odd' : 'even'), () => Map.groupBy([1, 2, 3], (x) => x % 2), () => [1, 2, 3, 4].filter((x) => x > 2), () => [1, 2].entries().next(), () => new Map([[1, 2]]).entries().next().value, () => [..."ab"].reverse(), () => Object.fromEntries([['a', 1]]), () => new Error('m', { cause: 5 }), () => Reflect.ownKeys({ a: 1, [S1]: 2 }), () => structuredClone([new Map([[1, { a: 1 }]]), [1.5], 'x']), () => { const [a, ...r] = new Set([1, 2, 3]); return r; }, () => (function () { return arguments; })(1, 'b'), () => ((...r) => r)(1, 2), () => [1, 2, 3].toSpliced(1, 1, 'x'), () => [, 1].concat([2, , 3])];
for (const f of E) { const a = f(), b = f(); let s = show(a, 3); if (Array.isArray(a)) { a.push('more'); a[0] = { z: 1 }; a.name = 'n'; } else if (a instanceof Map) a.set('k', a); else { a.more = 1; delete a.value; } s += show(a, 2) + show(b, 3); say(s); }
const err = (f) => { try { f(); } catch (e) { e.extra = 1; const c = e.constructor.name; e.name = 'Mine'; return c + String(e.name) + Object.keys(e).join() + Object.prototype.hasOwnProperty.call(e, 'message') + (e instanceof Error); } }; say(err(() => null.x), err(() => { throw new RangeError('r'); }), err(() => { class X extends TypeError { constructor() { super('m'); this.y = 1; } } throw new X(); }), err(() => { throw new AggregateError([1], 'a'); }), err(() => [].reduce((a, b) => a)));
