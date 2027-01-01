// Random steps on objects of every kind, in chains, with accessors, proxies and receivers. After each step it prints what was done and what came of it, what ran
// in between, and all that can be seen of the object: its keys in order, what is said of each, its prototype, whether it takes more. At the end a sum of it all.
'use strict';
const SEED = 4000012, STEPS = 12000;
let state = SEED;
function rnd(n) { state = (Math.imul(state, 1664525) + 1013904223) >>> 0; return Math.floor(state / 4294967296 * n); }
const pick = l => l[rnd(l.length)];
const S1 = Symbol('one'), S2 = Symbol(), S3 = Symbol.for('three');
class P0 { constructor(x) { this.a = x; this.b = 'p'; } get x() { return this.b; } set x(v) { this.b = v; } m() { return 1; } static s = 5; }
class P1 extends P0 { #h = 1; constructor(x) { super(x); this.c = [x]; } peek() { return this.#h; } grow() { this.#h = this.#h + 1; } get 2() { return 'two'; } }
class P2 { a = 1; b = 2.5; name = 'n'; }
function Old(x) { this.a = x; this.q = null; } Old.prototype.z = 7;
function args() { return arguments; }
function* gen() { yield 1; }
const makers = [
  () => ({}), () => ({ a: 1, b: 'x', c: null }), () => ({ a: 1.5, x: undefined }), () => ({ b: 1, 1: 'one', 0: 'zero' }), () => Object.create(null),
  () => ({ get a() { return this === undefined ? 0 : 'got'; }, set a(v) { log += typeof v; }, b: 2 }),
  () => [], () => [1, 2, 3], () => ['a', 'b'], () => [1.5, , 'x'], () => [[1], { a: 1 }], () => new Array(5), () => [true, false],
  () => new P0(rnd(5)), () => new P1(rnd(5)), () => new P2(), () => new Old(rnd(3)),
  () => function f(a, b) { return a; }, () => (a) => a, () => class K { static a = 1; static m() {} }, () => function* g() {}, () => async () => 1, () => ({ m() {} }).m, () => args.bind(null, 1),
  () => new Map([[1, 2]]), () => new Set([1]), () => new WeakMap(), () => /x/g, () => new Date(0), () => new Error('e'), () => new TypeError('t'),
  () => new Uint8Array([1, 2, 3]), () => new Float64Array(2), () => new Int16Array(4), () => new BigInt64Array(2), () => new Uint8ClampedArray([5, 6]), () => new Float32Array([0.5]), () => new ArrayBuffer(8), () => new DataView(new ArrayBuffer(8)),
  () => new String('héy'), () => new Number(3), () => new Boolean(false), () => Object(S1), () => Object(10n),
  () => args(1, 'z', 3), () => [1, 2][Symbol.iterator](), () => new Map()[Symbol.iterator](), () => new Set().values(), () => gen(), () => Promise.resolve(1),
  () => Object.freeze({ a: 1, b: 2 }), () => Object.freeze([1, 2]), () => Object.seal({ a: 1 }), () => Object.preventExtensions([1, 2]), () => Object.seal([1, , 3]),
  () => new Proxy({ a: 1 }, {}), () => new Proxy([1, 2], {}), () => new Proxy(function () {}, {}),
  () => new Proxy({ a: 1, b: 2 }, { get(t, k, r) { log += 'g'; return Reflect.get(t, k, r); }, set(t, k, v, r) { log += 's'; return Reflect.set(t, k, v, r); }, has(t, k) { log += 'h'; return Reflect.has(t, k); }, deleteProperty(t, k) { log += 'd'; return Reflect.deleteProperty(t, k); }, defineProperty(t, k, d) { log += 'D'; return Reflect.defineProperty(t, k, d); }, getOwnPropertyDescriptor(t, k) { log += 'o'; return Reflect.getOwnPropertyDescriptor(t, k); }, ownKeys(t) { log += 'k'; return Reflect.ownKeys(t); } }),
];
let log = '';
const objects = [];
const fill = i => { objects[i] = pick(makers)(); };
for (let i = 0; i < 60; i++) fill(i);
const keys = ['a', 'b', 'c', 'x', 'z', 'q', 'name', 'length', 'prototype', 'message', 'lastIndex', 'constructor', 'm', '0', '1', '2', '3', 0, 1, 2, 5, 40, '-0', '1.5', '01', 'NaN', 4294967294, '4294967295', -1, S1, S2, S3, Symbol.toStringTag, 'é', '€uro', 'long name with spaces', 'byteLength', 'size', 'k1', 'k2', 'k3', 'k4', 'k5', 'k6', 'k7', 'k8', 'k9'];
const getter = function () { log += 'G'; return typeof this; }, setter = function (v) { log += 'S' + typeof v; };
const value = () => { const n = rnd(16); return n < 5 ? n : n === 5 ? 1.25 : n === 6 ? 'text' : n === 7 ? null : n === 8 ? undefined : n === 9 ? true : n === 10 ? -0 : n === 11 ? NaN : n === 12 ? 3000000000 : n === 13 ? [n] : n === 14 ? 10n : S2; };
const bit = () => rnd(3) === 0 ? undefined : rnd(2) === 0;
function describe() {
  const d = {}, e = bit(), c = bit(), w = bit();
  if (e !== undefined) d.enumerable = e; if (c !== undefined) d.configurable = c;
  const n = rnd(4);
  if (n === 0) { d.get = rnd(3) ? getter : undefined; if (rnd(2)) d.set = setter; } else if (n === 1 && rnd(3) === 0) d.set = setter; else { if (rnd(5)) d.value = value(); if (w !== undefined) d.writable = w; }
  return d;
}
const known = new Map([[Object.prototype, 'O'], [Array.prototype, 'A'], [Function.prototype, 'F'], [getter, 'getter'], [setter, 'setter']]);
function said(v) {
  if (typeof v === 'symbol') return v.toString(); if (typeof v === 'bigint') return v + 'n'; if (Object.is(v, -0)) return '-0';
  if (typeof v !== 'object' && typeof v !== 'function' || v === null) return typeof v + String(v);
  const i = objects.indexOf(v); return i >= 0 ? '#' + i : known.has(v) ? known.get(v) : typeof v;
}
function seen(o) {
  let t = '';
  for (const k of Reflect.ownKeys(o)) {
    if (k === 'stack') { t += 'stack '; continue; }
    const d = Reflect.getOwnPropertyDescriptor(o, k); if (d === undefined) { t += String(k) + '? '; continue; }
    t += String(k) + (d.enumerable ? 'e' : '') + (d.configurable ? 'c' : '') + (d.writable ? 'w' : '') + ('value' in d ? '=' + said(d.value) : '<' + said(d.get) + said(d.set)) + ' ';
  }
  return t + '^' + said(Reflect.getPrototypeOf(o)) + (Reflect.isExtensible(o) ? '+' : '-');
}
let sum = 0;
function count(t) { for (let i = 0; i < t.length; i++) sum = (Math.imul(sum, 31) + t.charCodeAt(i)) >>> 0; }
const say = v => { try { return said(v); } catch (e) { return e.name; } };
// Node converts what is set for a list of numbers that is only above the object, where the standard doesn't. So nothing is set there that can't be.
function tame(o, v, to) {
  for (let q = o; q !== null; q = Reflect.getPrototypeOf(q)) if (ArrayBuffer.isView(q)) return q === to ? v : typeof q[0] === 'bigint' ? 10n : typeof v === 'bigint' || typeof v === 'symbol' ? 1 : v;
  return v;
}
// Not here: a getter for the `message` of an error, since Ibex asks for that when somebody wants to see `stack`, and Node when it is made. And what Node itself gets wrong: `for in` leaves out names above a String, a list that is fixed gets other rules by a definition, and `freeze` and `isFrozen` don't look at `length` and `prototype`.
const text = o => { for (let q = o; q !== null; q = Reflect.getPrototypeOf(q)) try { String.prototype.valueOf.call(q); return true; } catch { } return false; };
const settled = (o, k) => Array.isArray(o) && !Reflect.isExtensible(o) || k === 'message' && Object.hasOwn(o, 'stack'), open = o => ['length', 'prototype'].some(k => { const d = Reflect.getOwnPropertyDescriptor(o, k); return d !== undefined && d.writable; });
const steps = {
  get: (o, k) => said(o[k]), set: (o, k, v) => { o[k] = v; return 'ok'; }, define: (o, k) => { if (settled(o, k)) return 'no'; Object.defineProperty(o, k, describe()); return 'ok'; }, reflect: (o, k) => settled(o, k) ? 'no' : Reflect.defineProperty(o, k, describe()),
  remove: (o, k) => Reflect.deleteProperty(o, k), strict: (o, k) => { delete o[k]; return 'ok'; }, has: (o, k) => k in o, own: (o, k) => Object.hasOwn(o, k), recv: (o, k, v, p) => Reflect.set(o, k, v, p), from: (o, k, v, p) => said(Reflect.get(o, k, p)),
  names: o => Object.keys(o).join() + Object.getOwnPropertyNames(o).length, symbols: o => Object.getOwnPropertySymbols(o).length, loop: o => { if (text(o)) return 'no'; let t = ''; for (const k in o) if (String(Number(k)) !== k && k !== '-0') t += k + ','; log = ''; return t; }, spread: o => { const c = { ...o }; return Object.keys(c).join(); }, assign: (o, k, v, p) => { if (tame(o, 5n, o) !== 5n) return 'no'; Object.assign(o, p); return 'ok'; },
  proto: (o, k, v, p) => objects.indexOf(p) < objects.indexOf(o) ? Reflect.setPrototypeOf(o, rnd(6) === 0 ? null : p) : 'no', above: o => { const p = Object.getPrototypeOf(o); return p === null ? 'none' : said(p); },
  prevent: o => rnd(4) === 0 ? Reflect.preventExtensions(o) : 'no', seal: o => rnd(5) === 0 && !ArrayBuffer.isView(o) ? said(Object.seal(o)) : 'no', freeze: o => rnd(8) === 0 && !ArrayBuffer.isView(o) && (Reflect.isExtensible(o) || typeof o !== 'function' && !Array.isArray(o)) ? said(Object.freeze(o)) : 'no', fixed: o => ArrayBuffer.isView(o) ? 'no' : [open(o) || Object.isFrozen(o), Object.isSealed(o), Object.isExtensible(o)].join(),
  length: o => { if (Array.isArray(o)) { o.length = rnd(8); return o.length; } return said(o.length); }, push: (o, k, v) => { if (Array.isArray(o)) return o.push(v); return 'no'; }, pop: o => Array.isArray(o) ? said(o.pop()) : 'no', shift: o => Array.isArray(o) ? said(o.shift()) : 'no', splice: (o, k, v) => Array.isArray(o) ? o.splice(rnd(3), rnd(3), v).length : 'no',
  tag: o => Object.prototype.toString.call(o), field: o => { o.a = 5; return said(o.a); }, field2: (o, k, v) => { o.b = v; return said(o.b); }, field3: (o, k, v) => { o.k3 = v; return said(o.k3); }, index: (o, k, v) => { o[1] = v; return said(o[1]); }, plus: o => { o.c += 1; return said(o.c); }, count: o => { o.z++; return said(o.z); }, method: o => typeof o.m === 'function' && o instanceof P0 ? o.m() : 'no', private: o => o instanceof P1 ? (o.grow(), o.peek()) : 'no', is: o => [o instanceof P0, o instanceof Array, o instanceof Old].join(), new: () => 'new',
};
const long = o => Array.isArray(o) && o.length > 1000, slow = { pop: 1, shift: 1, splice: 1 };      // these go over all places
const which = Object.keys(steps);
for (let n = 1; n <= STEPS; n++) {
  const i = rnd(objects.length), o = objects[i], name = pick(which), k = pick(keys), p = objects[rnd(objects.length)], v = tame(o, value(), name === 'recv' ? p : o); log = '';
  let r; try { r = slow[name] && long(o) ? 'long' : String(steps[name](o, k, v, p)); } catch (e) { r = e instanceof Error ? 'throws ' + e.name : 'throws ' + typeof e; }
  let t; const l = log; try { t = seen(o); } catch (e) { t = e.name; }
  console.log(n, name, String(k), say(v), 'on', i, 'with', say(p), '->', r, l, t);
  count(r); count(l); count(t);
  if (name === 'new' || rnd(40) === 0) fill(i);
}
console.log('all', sum);
