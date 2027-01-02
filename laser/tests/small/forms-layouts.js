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
// Objects of every layout get something that doesn't fit, at a random moment: while a loop goes over them, while a callback has them, while a generator waits with them, inside of a `try`.
class P { constructor(a, b) { this.a = a; this.b = b; } sum() { return this.a + this.b; } }
class Q extends P { constructor(a, b, c) { super(a, b); this.c = c; this.list = [a, b]; } sum() { return super.sum() + this.c; } }
class R { #hid = 7; x = 1; constructor(x) { this.x = x; } get hid() { return this.#hid; } set hid(v) { this.#hid = v; } }
class E extends Error { constructor(m, code) { super(m); this.code = code; } }
const MAKE = [
  (i) => new P(i, i + 1), (i) => new Q(i, i + 0.5, i * 2), (i) => new R(i), (i) => ({ a: i, b: i + 1, name: 'n' + i }), (i) => ({ a: i, b: 2, inner: { deep: i, list: [i, i + 1] } }),
  (i) => [i, i + 1, i + 2, i + 3], (i) => ['t' + i, 'u', 'v'], (i) => [{ a: i, b: 1 }, { a: i + 1, b: 2 }], (i) => [i, 'pair' + i], (i) => [i + 0.5, i + 0.25],
  (i) => { const d = {}; for (let j = 0; j < 5; j++) d['key' + j] = i + j; return d; }, (i) => { const d = {}; for (let j = 0; j < 12; j++) d['k' + j] = 'v' + (i + j); return d; },
  (i) => JSON.parse('{"a":' + i + ',"b":2,"c":[1,2,' + i + '],"d":{"e":"x' + i + '"}}'), (i) => JSON.parse('[{"a":' + i + ',"b":1},{"a":2,"b":3},{"a":4,"b":5}]'), (i) => new Map([['a', i], ['b', i + 1]]), (i) => new Set([i, i + 1, i + 2]),
  (i) => new E('bad ' + i, i), (i) => [true, false, i % 2 === 0], (i) => { const o = { a: i, b: 1 }; if (i % 2) o.c = 'odd'; if (i % 3) o.d = i; return o; }, (i) => [[i, 1], [i + 1, 2], [i + 2, 3]],
];
const VALUES = [0, 1, -0, NaN, 1.5, 2 ** 40, -7, 'text', '', true, false, null, undefined, { a: 1, b: 2 }, [1, 2, 3], ['a'], S1, 5n, new P(1, 2)];
const KEYS = ['a', 'b', 'c', 'x', 'name', 'extra', 'key2', 'k3', '0', '1', '2', '7', 'length', 'constructor', S1, 'inner', 'message', 'toString', 'code'];
const WILD = [
  (o, k, v) => { o[k] = v; }, (o, k, v) => { o[k] = v; }, (o, k) => { delete o[k]; }, (o, k) => { delete o[k]; o[k] = 'again'; },
  (o, k, v) => { Object.defineProperty(o, k, { get() { return v; }, enumerable: true, configurable: true }); }, (o, k, v) => { Object.defineProperty(o, k, { value: v, writable: false, enumerable: false, configurable: true }); },
  (o) => { Object.setPrototypeOf(o, { above: 1 }); }, (o) => { Object.setPrototypeOf(o, null); }, (o) => { Object.freeze(o); }, (o) => { Object.seal(o); }, (o) => { Object.preventExtensions(o); },
  (o, k, v) => { if (Array.isArray(o)) o[o.length + 2] = v; else o[S2] = v; }, (o, k, v) => { if (Array.isArray(o)) o.push(v); else Object.assign(o, { a: v, z: v }); }, (o) => { if (Array.isArray(o)) o.length = 1; else o.b = o; },
  (o, k, v) => { if (Array.isArray(o)) o.unshift(v); else if (o instanceof Map) o.set(k, v); else if (o instanceof Set) o.add(v); else o[k] = [v]; }, (o, k, v) => { if (Array.isArray(o)) o.fill(v, 1); else o.a = v; },
  (o) => { if (Array.isArray(o)) o.sort(); else for (const k of Object.keys(o)) o[k] = 'all'; }, (o) => { if (Array.isArray(o)) o.splice(1, 1, 'x', { y: 1 }); else delete o.b; },
];
let when = 0, target = null, kept = null;
const maybe = () => { if (--when === 0) { const w = one(WILD), k = one(KEYS), v = any(one(VALUES)); try { w(target, k, v); } catch (e) { add(e.constructor.name); } } };
const read = (o) => { let s = ''; s += show(o.a, 0) + show(o.b, 0); maybe(); s += show(o.a, 0) + show(o.b, 0) + show(o.c, 0) + show(o.name, 0) + show(o[0], 0) + show(o.length, 0); return s; };
const WAYS = [
  (l) => { let s = ''; for (const o of l) { maybe(); s += read(o); } return s; },
  (l) => l.map((o, i) => { maybe(); return i + read(o); }).join('|'),
  (l) => { let s = ''; for (let i = 0; i < l.length; i++) { const o = l[i]; if (Array.isArray(o)) for (const x of o) { maybe(); s += show(x, 1); } else for (const k in o) { maybe(); s += k + show(o[k], 1); } } return s; },
  (l) => { function* g(o) { yield show(o.a, 1); maybe(); yield show(o, 1); maybe(); yield show(o.b, 1); } let s = ''; const all = l.map((o) => g(o)); for (let i = 0; i < 4; i++) for (const t of all) s += t.next().value + ' '; return s; },
  (l) => { let s = ''; for (const o of l) { try { maybe(); s += o.b.toFixed(1); if (o.a > 2) throw o; s += o.a.toString(); } catch (e) { s += e === o ? 'same' : e.constructor.name; } finally { maybe(); s += show(o.b, 0); } } return s; },
  (l) => { let s = 0; const f = (o) => { let t = 0; for (let i = 0; i < 3; i++) { o.a = o.a + 1; maybe(); t += o.a; } return t; }; for (const o of l) { try { s += f(o); } catch (e) { s += 'E'; } } return '' + s; },
  (l) => l.reduce((s, o) => { maybe(); const { a, b, ...rest } = o; maybe(); return s + show(a, 0) + show(rest, 1) + show({ ...o, a: 1 }, 1); }, ''),
  (l) => { let s = ''; for (const o of l) { const [p, q, ...r] = Array.isArray(o) ? o : Object.values(o); maybe(); s += show(p, 0) + show(q, 0) + r.length; if (typeof o.sum === 'function') s += show(o.sum(), 0); } return s; },
];
for (let round = 0; round < 900; round++) {
  const make = MAKE[round % MAKE.length], list = []; for (let i = 0; i < 5; i++) list.push(make(luck(100)));
  target = one(list); kept = target; when = 1 + luck(12); const way = one(WAYS);
  let s; try { s = way(list); } catch (e) { s = e.constructor.name; }
  add(s); add(String(list.indexOf(kept))); for (const o of list) add(all(o));
  if (round % 60 === 59) say(round, sum, show(list, 2));
}

// COPIES. What `{ ...a, x }` and `{ a, ...rest }` make of every sort of source, with names that are numbers, names given twice, and more than a record has room for.
const FROM = [() => ({ a: 1, b: 'x' }), () => ({ b: 1, a: 'x' }), () => ({ 0: 'zero', a: 1 }), () => ({ '2x': 1, a: 2 }), () => ({ a: 1, [S1]: 2 }), () => { const d = {}; for (let i = 0; i < 9; i++) d['n' + i] = i; return d; }, () => { const d = {}; for (let i = 0; i < 260; i++) d['n' + i] = i; return d; }, () => JSON.parse('{"a":1,"b":{"c":2},"d":[1]}'), () => { const d = JSON.parse('{"a":1,"b":2,"d":3}'); delete d.b; return d; }, () => { const o = { a: 1 }; if (luck(2)) o.b = 'late'; o.c = undefined; return o; }, () => ({ get a() { return 'got'; }, b: 2 }), () => Object.defineProperty({ a: 1, b: 2 }, 'h', { value: 3 }), () => Object.freeze({ a: 1, b: 2 }), () => [5, 6], () => null, () => 'text', () => 7, () => new Map([[1, 2]]), () => { class A { #p = 1; a = 2; } return new A(); }];
const LITS = [(v, w) => ({ ...v, a: w }), (v, w) => ({ a: w, ...v }), (v, w) => ({ ...v, z: w }), (v, w) => ({ z: w, ...v, y: 1 }), (v, w) => ({ ...v }), (v, w) => ({ ...v, 3: w }), (v, w) => ({ ...v, ...w }), (v, w) => ({ ...w, b: 1, ...v, y: 2 }), (v, w) => ({ ...v, a: 1, b: 'x' }), (v, w) => ({ a: 0, b: '', ...v }), (v, w) => ({ ...v, a: undefined })];
const RESTS = [({ a, ...r }) => r, ({ b, ...r }) => ({ ...r, b }), ({ a, b, ...r }) => r, ({ z, ...r }) => r, ({ n3, ...r }) => ({ ...r, key: n3 }), ({ a, ...r }) => ({ a: 'new', ...r })];
const told = (k, s) => { add(s); if (k === 0) say(s); };
for (let k = 0; k < 3; k++) for (const f of FROM) { for (const g of LITS) { const v = f(), w = one(FROM.filter((_, j) => j !== 6))(), c = g(v, w); told(k, show(c) + Object.keys(c).join() + JSON.stringify(c) + (c === v)); c.a = 'changed'; c.more = v; told(k, show(v, 1) + show(c, 1)); } for (const g of RESTS) told(k, trying(() => { const c = g(f()); const s = show(c); c.b = 9; return s + show(c); })); if (k === 0) say(show(f(), 1).slice(0, 60), sum); } say('copies', sum);
const same = []; for (let i = 0; i < 2000; i++) { const x = { id: i, name: 'n' + i % 7, on: i % 3 === 0 }; const { id, ...rest } = x; const y = { ...rest, id: i + 1 }, z = { ...x, on: i % 500 === 499 ? 'odd' : !x.on }; same.push(y.id + z.on + Object.keys(y).length); if (i === 1200) Object.defineProperty(Object.prototype, 'on', { set(v) { throw 1; }, get() { return 'proto'; }, configurable: true }); } delete Object.prototype.on; say('same', same.slice(1190, 1210).join(), same.slice(-3).join());
// Records with more names than fit into one word.
const wideOne = (a) => ({ p0: 't' + a, p1: a + 1, p2: a + 2, p3: 't' + a, p4: a + 4, p5: a + 5, p6: 't' + a, p7: a + 7, p8: a + 8, p9: 't' + a, p10: a + 10, p11: a + 11, p12: 't' + a, p13: a + 13, p14: a + 14, p15: 't' + a, p16: a + 16, p17: a + 17, p18: 't' + a, p19: a + 19, p20: a + 20, p21: 't' + a, p22: a + 22, p23: a + 23, p24: 't' + a, p25: a + 25, p26: a + 26, p27: 't' + a, p28: a + 28, p29: a + 29, p30: 't' + a, p31: a + 31, p32: a + 32, p33: 't' + a, p34: a + 34, p35: a + 35, p36: 't' + a, p37: a + 37, p38: a + 38, p39: 't' + a, p40: a + 40, p41: a + 41, p42: 't' + a, p43: a + 43, p44: a + 44, p45: 't' + a, p46: a + 46, p47: a + 47, p48: 't' + a, p49: a + 49, p50: a + 50, p51: 't' + a, p52: a + 52, p53: a + 53, p54: 't' + a, p55: a + 55, p56: a + 56, p57: 't' + a, p58: a + 58, p59: a + 59, p60: 't' + a, p61: a + 61, p62: a + 62, p63: 't' + a, p64: a + 64, p65: a + 65, p66: 't' + a, p67: a + 67, p68: a + 68, p69: 't' + a }); let wideSum = 0;
for (let i = 0; i < 60; i++) { const o = wideOne(i), c = { ...o, p3: i % 20 === 19 ? null : 'new' }, { p1, p69, ...left } = c, d = { ...left, p69, p1 }; if (i % 7 === 3) c.late = i; if (i % 11 === 5) delete d.p40; if (i % 13 === 6) Object.freeze(o); const e = { ...o }; e.p5 = 'e'; wideSum += c.p4 + d.p7 + p1 + p69 + (left.p1 ? 1000 : 0); add(show(o) + show(c) + show(left) + show(d) + show(e) + Object.keys(d).join() + (o.p5 === i + 5)); } say('wide', sum, wideSum);
