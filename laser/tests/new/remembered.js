'use strict';
// What places in the program remember about names and functions, and what makes it wrong.
const out = []; const say = (...a) => out.push(a.map((x) => typeof x === 'string' ? x : JSON.stringify(x) ?? String(x)).join(' '));
const tries = (f) => { try { return f(); } catch (e) { return e.constructor.name; } };
// A new property by a computed name, after which something above gets a setter, a getter alone, or is frozen.
const put = (o, k, v) => { o[k] = v; return o; }, read = (o, k) => o[k], get = (o) => o.late, has = (o, k) => k in o;
for (const how of ['setter', 'getter', 'fixed', 'plain', 'frozen', 'proxy', 'swapped']) {
  const top = { base: 1 }, mid = Object.create(top); let calls = 0, r = [];
  const fresh = () => Object.create(mid);
  for (let i = 0; i < 300; i++) { const o = put(fresh(), 'late', i); r.push(o.late); put(o, 'n' + i % 7, i); }
  say(how, r.reduce((a, b) => a + b, 0), get(fresh()), read(fresh(), 'late'), has(fresh(), 'late'));
  if (how === 'setter') Object.defineProperty(top, 'late', { get() { return 'got'; }, set(v) { calls += v; }, configurable: true });
  if (how === 'getter') Object.defineProperty(mid, 'late', { get() { return 'only'; }, configurable: true });
  if (how === 'fixed') Object.defineProperty(top, 'late', { value: 7, writable: false, configurable: true });
  if (how === 'plain') top.late = 8;
  if (how === 'frozen') { mid.late = 9; Object.freeze(mid); }
  if (how === 'proxy') Object.setPrototypeOf(mid, new Proxy({ late: 3 }, { set(t, k, v, o) { calls += v; return Reflect.defineProperty(o, k, { value: v * 2, writable: true, enumerable: true, configurable: true }); } }));
  if (how === 'swapped') Object.setPrototypeOf(mid, { set late(v) { calls += 100 + v; }, get late() { return 'new'; } });
  for (let i = 1; i < 4; i++) { const o = fresh(); say(tries(() => { put(o, 'late', i); return 'ok'; }), o.late, Object.keys(o), read(o, 'late'), get(o), has(o, 'late'), calls); }
  delete top.late; say(tries(() => put(fresh(), 'late', 5).late), calls);
}
// The same name at another place in each object, or in none, by turns and in long runs.
const objs = []; for (let i = 0; i < 40; i++) { const o = {}; for (let j = 0; j < i % 13; j++) o['p' + i + '_' + j] = j; if (i % 5) Object.defineProperty(o, 'mark', { value: i, enumerable: i % 2 === 0, writable: i % 3 === 0, configurable: true }); for (let j = 0; j < i % 4; j++) o['q' + j] = j; objs.push(o); }
let sum = 0, none = 0; const mark = (o) => o.mark; for (let t = 0; t < 40; t++) for (let i = 0; i < 40; i++) { const v = mark(objs[t % 3 ? i : t]); if (v === undefined) none++; else sum += v; } say(sum, none);
for (const o of objs) { delete o.mark; } for (const o of objs) sum += mark(o) === undefined ? 1 : 100; objs[3].mark = 5; objs[4].mark = 6; Object.defineProperty(objs[5], 'mark', { get() { return 50; } }); say(sum, objs.map(mark));
// Built-in functions in variables, and variables of such names that hold something else.
const O = Object, { getPrototypeOf, freeze, isFrozen, keys } = O, isArray = Array.isArray, hasOwn = O.prototype.hasOwnProperty, shown = O.prototype.propertyIsEnumerable, notNumber = Number.isNaN, any = isNaN;
var getProto = O.getPrototypeOf, fix = O.freeze, fixed = O.isFrozen, list = O.keys, own = O.prototype.hasOwnProperty, seen = O.prototype.propertyIsEnumerable, nan = Number.isNaN, wide = isNaN;
class A { constructor() { this.a = 1; } get g() { return 1; } } class B extends A { constructor() { super(); this.b = 2; } }
const things = [{}, { a: 1 }, [], [1, 2], new A, new B, Object.create(null), Object.create({ up: 1 }), () => 1, function f() {}, A, new Map, new Set, /x/g, new Date(0), 'text', 5, NaN, -0, true, Symbol.iterator, new Proxy([], {}), new Proxy({ z: 1 }, {}), new Uint8Array(2), Object.freeze({ f: 1 }), Object.freeze([1]), Object.freeze(new A)];
for (let t = 0; t < 20; t++) for (const [i, x] of things.entries()) {
  const names = ['a', 'length', 'g', 'z', 'up', '0', 'prototype', 'lastIndex'], r = [
    tries(() => { const p = getPrototypeOf(x); return p === null ? 'null' : p.constructor.name + (p === getProto(x)); }), isFrozen(x), fixed(x), isArray(x), notNumber(x), nan(x), tries(() => any(x)), tries(() => wide(x)), tries(() => keys(x).join()), tries(() => list(x).join()),
    names.map((n) => +hasOwn.call(x, n) + '' + +own.call(x, n) + +shown.call(x, n) + +seen.call(x, n) + +Object.prototype.propertyIsEnumerable.call(x, n)).join(' ')];
  if (!t) say(i, ...r); else if (t === 19) say(i, r.join('|').length);
}
say(tries(() => getPrototypeOf(null)), tries(() => getProto(undefined)), tries(() => hasOwn.call(null, 'a')), tries(() => shown.call(undefined, 'a')), tries(() => keys(null)), freeze(5), fix('x'), freeze(null), fix());
{ let freeze = (x) => ({ mine: x }), isFrozen = () => 'mine', keys = (x) => 'k' + x, getPrototypeOf = (x) => [x]; say(freeze(1), isFrozen(1), keys(1), getPrototypeOf(1)); }
var later = O.isFrozen; const ask = (x) => later(x); let c = 0; for (let i = 0; i < 100; i++) c += ask(i % 2 ? things[24] : {}) ? 1 : 0; later = () => 'other'; say(c, ask({}));
// pop() on lists of every sort, down to nothing and with gaps.
const pops = (l) => { const r = []; for (let i = 0; i < 6; i++) r.push(l.pop()); r.push(l.length); l.push(l.length); r.push(l.pop()); return r; };
say(pops([1, 2, 3]), pops([1.5, 2.5]), pops(['a', 'b']), pops([{ a: 1 }, { a: 2 }]), pops([1, 'x', null, undefined]), pops([, 1, , 2]), pops([]), pops([true, false]), pops([[1], [2]]), tries(() => pops(Object.freeze([1]))), pops({ pop() { return 'own'; }, push() {}, length: 4 }));
const jobs = []; let done = 0; for (let i = 0; i < 50; i++) { jobs.push(() => { done += i; if (i % 10 === 0 && i) jobs.push(() => { done += 1000; }); }); } while (jobs.length) { const j = jobs.pop(); j(); } say(done, jobs.pop());
console.log(out.join('\n'));
