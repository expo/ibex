"use strict";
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
// Objects of every layout that are frozen, sealed or can't be extended, and what programs then try, read, copy and hand on.
class P { constructor(a) { this.a = a; this.b = { deep: a }; } get up() { return this.a; } set up(v) { this.a = v; } inc() { this.a++; return this.a; } }
class Q extends P { #own = 5; constructor(a) { super(a); this.l = [a, 1]; } bump() { return ++this.#own; } }
class S extends P { static s = { a: 1 }; } class M extends Map { x = 1; } class L extends Array { first() { return this[0]; } }
const MAKE = [
  (i) => ({ a: i, b: 2 }), (i) => ({ a: 'x' + i, b: { c: i } }), (i) => new P(i), (i) => new Q(i), (i) => new S(i), (i) => [i, 2, 3], (i) => ['a' + i, 'b'], (i) => [{ a: i }, { a: 2 }], (i) => [i, 'pair'], (i) => [[i, 1], [2, 3]], () => [], (i) => { const d = {}; for (let j = 0; j < 10; j++) d['k' + j] = i + j; return d; },
  (i) => { const o = { a: i, b: 1 }; if (i % 2) o.c = 3; return o; }, (i) => JSON.parse('{"a":' + i + ',"b":[1,2]}'), (i) => new Map([['a', i]]), (i) => new Set([i]), (i) => new M([[1, i]]), (i) => { const l = new L(); l.push(i, 2); return l; }, (i) => function f(a, b) { return i; }, (i) => (a) => i, () => class K { static a = 1; m() {} }, (i) => new Error('e' + i), (i) => ({ a: i, get b() { return this.a; } }), (i) => ({ a: undefined, b: null, c: i }), (i) => new Date(i), (i) => /x/g, (i) => new Uint8Array(0), (i) => Object('text'),
];
// Node leaves `length` writable if an empty list is frozen that couldn't be extended before.
const HOW = [(o) => Object.freeze(o), (o) => Object.freeze(o), (o) => Object.freeze(o), (o) => Object.seal(o), (o) => Object.preventExtensions(o)].map((f) => (o) => bare(o) ? o : f(o));
const strictly = (f) => { 'use strict'; return trying(f); };
const TRY = [
  (o) => { o.a = 9; }, (o) => { o.b = 'nine'; }, (o) => { o.new = 1; }, (o) => { delete o.a; }, (o) => { delete o.none; }, (o) => { o[0] = 7; }, (o) => { o[1]++; }, (o) => { o.push(1); return 1; }, (o) => { o.pop(); }, (o) => { o.length = 0; }, (o) => { o.length = 3; }, (o) => { o.sort(); }, (o) => { o.reverse(); }, (o) => { o.inc(); }, (o) => { o.up = 3; }, (o) => o.up, (o) => o.bump && o.bump(),
  (o) => { Object.defineProperty(o, 'a', { value: 5 }); }, (o) => { Object.defineProperty(o, 'a', { value: o.a }); }, (o) => { Object.defineProperty(o, 'a', { get() { return 1; } }); }, (o) => { Object.setPrototypeOf(o, {}); }, (o) => { Object.setPrototypeOf(o, Object.getPrototypeOf(o)); }, (o) => { o[S1] = 1; }, (o) => { Object.assign(o, { a: 1 }); }, (o) => { if (o.b && typeof o.b === 'object') o.b.deep = 'changed'; }, (o) => { if (o.l) o.l.push('in'); }, (o) => { if (o.set) o.set('n', 1); }, (o) => { if (o.add) o.add('n'); },
  (o) => { o.name = 'other'; }, (o) => { if (typeof o === 'function') o.prototype = 1; }, (o) => { for (const k in o) o[k] = 0; }, (o) => { if (Array.isArray(o)) o.splice(0, 1); }, (o) => { if (Array.isArray(o)) o.fill(0); }, (o) => { if (Array.isArray(o)) o.copyWithin(0, 1); }, (o) => { if (Array.isArray(o)) [o[0], o[1]] = [o[1], o[0]]; }, (o) => Reflect.set(o, 'a', 1), (o) => Reflect.deleteProperty(o, 'a'), (o) => Reflect.defineProperty(o, 'zz', { value: 1 }), (o) => { o.message = 'm'; },
];
const READ = [
  (o) => all(o), (o) => show({ ...o }), (o) => { const { a, ...r } = o; return show([a, r]); }, (o) => { let s = ''; for (const k in o) s += k + show(o[k]); return s; }, (o) => Array.isArray(o) ? o.map((x) => show(x)).join('/') : Object.entries(o).join('/'), (o) => { let s = 0; if (Array.isArray(o)) { for (const x of o) s += show(x); s += o.length; } return s + o.a + o.b; }, (o) => Array.isArray(o) ? [...o, 1].length + show(o.slice(1)) + show(o.concat([4])) + o.indexOf(2) + o.includes(2) : show(o.a), (o) => JSON.stringify([o, { o }]), (o) => trying(() => structuredClone(o)), (o) => typeof o === 'function' ? trying(() => o(1)) + o.length + o.name : String(Object.prototype.toString.call(o)),
  (o) => [bare(o) || typeof o === 'function' ? 'none' : Object.isFrozen(o), Object.isSealed(o), Object.isExtensible(o)].join(), (o) => show(Object.getOwnPropertyDescriptors(o)), (o) => { const c = Object.create(o); return trying(() => { c.a = 2; return c.a; }) + show(c.b); }, (o) => { const m = new Map([[o, 1]]); return m.get(o) + ' ' + new Set([o, o]).size; }, (o) => show(Object.values(o)) + ('a' in o) + Object.hasOwn(o, 'b'), (o) => o === any(o), (o) => { const l = [o, MAKE[0](1)]; l[1] = o; return l[0] === l[1]; },
];
for (let m = 0; m < MAKE.length; m++) { let s = ''; for (const h of HOW.slice(2)) for (const t of TRY) { const o = MAKE[m](m); const r = h(o); s += (r === o) + strictly(() => t(o)) + show(o) + ';'; } say(m, s); say(sum); }
for (let round = 0; round < 3000; round++) {
  const o = one(MAKE)(luck(20)), keep = [o, { o }], other = one(MAKE)(1); if (luck(4)) one(HOW)(o);
  for (let i = 0; i < 4; i++) { add(trying(() => one(READ)(o))); add(strictly(() => one(TRY)(o))); if (luck(8) === 0) one(HOW)(o); if (luck(8) === 0) add(trying(() => { for (const k of Object.keys(o)) other[k] = o[k]; return all(other); })); }
  add(all(o) + (keep[0] === o) + (keep[1].o === o)); if (round % 300 === 299) say(round, sum);
}
// While a loop goes over it.
const list = [{ a: 1, b: 2 }, { a: 3, b: 4 }, { a: 5, b: 6 }]; let s = ''; for (const o of list) { if (o.a === 3) { Object.freeze(list); Object.freeze(list[2]); } s += trying(() => { o.a += 1; list[0] = { a: 9, b: 1 }; return o.a; }) + ' '; } say(s, show(list));
const sums = (l) => { let t = 0; for (let i = 0; i < l.length; i++) t += l[i].a * l[i].b; return t; }; const frozen = Object.freeze([1, 2, 3].map((a) => Object.freeze({ a, b: a * 2 }))); let t = 0; for (let i = 0; i < 50; i++) t += sums(frozen) + sums(list); say(t);
