// Every kind of function, called in every way, with several numbers of arguments: `this`, the arguments, `new.target`, and what comes out.
'use strict';
const log = [];
const seen = new Map();
let ids = 0;
function id(x) {
  if (x === undefined) return 'undefined';
  if (x === null) return 'null';
  if (typeof x === 'function') { if (!seen.has(x)) seen.set(x, 'f' + ++ids + ':' + String(x.name)); return seen.get(x); }
  if (typeof x === 'object') {
    if (Array.isArray(x)) return '[' + x.length + '|' + x.slice(0, 4).map(id).join(',') + ']';
    const c = Object.getPrototypeOf(x); return '{' + (c && typeof c.constructor === 'function' ? c.constructor.name : 'none') + ' ' + Object.keys(x).slice(0, 5).map(k => k + '=' + (typeof x[k] === 'object' ? 'o' : typeof x[k] === 'function' ? 'f' : String(x[k]))).join(' ') + '}';
  }
  return typeof x + ' ' + String(x);
}
function say(what, me, nt, args) { log.push(what + ' this=' + id(me) + ' new=' + id(nt) + ' n=' + args.length + ' ' + id(args[0]) + ' ' + id(args[args.length - 1])); }

class Base { constructor(...a) { this.base = a.length; say('Base', this, new.target, a); } hi() { return 'hi' + this.base; } static make() { return new this(1, 2); } }
class Field extends Base { x = 5; #p = 7; get p() { return this.#p; } static has(o) { return #p in o; } }
class Deep extends Field { constructor(a, b) { super(a, b, a); this.deep = b; say('Deep', this, new.target, [a, b]); } hi() { return super.hi() + '!'; } }
class Arr extends Array { sum() { let s = 0; for (const x of this) s += x; return s; } }
class Err extends TypeError { constructor(m) { super(m + '!'); this.extra = 1; } }
class Null extends null { constructor() { return Object.create(Null.prototype, { made: { value: 1, enumerable: true } }); } }
class Gives extends Base { constructor(x) { super(); return x; } }
class Nothing extends Base { constructor(x) { if (x) super(); } }
class Twice extends Base { constructor() { super(); super(); } }
function Old(a, b) { if (new.target) { this.a = a; this.b = b; } say('Old', this, new.target, arguments); return a; }
Old.prototype.sum = function () { return this.a + this.b; };
class OfOld extends Old { constructor(...a) { super(...a); this.c = 3; } }
const o = {
  m(a, b) { say('m', this, undefined, [...arguments]); return b; },
  get g() { say('g', this, undefined, []); return 5; },
  set g(x) { say('set g', this, undefined, [x]); },
  *gen(a, b) { say('gen', this, undefined, [...arguments]); const x = yield a; yield x; return b; },
  async as(a, b) { say('as', this, undefined, [...arguments]); await null; return b; },
  async *ag(a, b) { yield a; yield b; },
  arrow: (a, b) => { say('arrow', undefined, undefined, [a, b]); return b; },
  rest: (a, ...r) => { say('rest', undefined, undefined, [a, ...r]); return r.length; },
  dflt(a = 1, { b = 2 } = {}) { say('dflt', this, undefined, [a, b]); return a + b; },
};
function plain(a, b) { say('plain', this, new.target, [...arguments]); return b; }
const bound = plain.bind({ q: 1 }, 'one');
const twice = bound.bind({ q: 2 }, 'two');
const thrice = twice.bind(null);
const proxy = new Proxy(plain, {});
const trap = new Proxy(plain, { apply(t, me, a) { log.push('apply trap ' + a.length); return Reflect.apply(t, me, a); }, construct(t, a, n) { log.push('construct trap ' + a.length + ' ' + (n === trap)); return Reflect.construct(t, a, Base); } });
const kinds = { plain, method: o.m, getter: Object.getOwnPropertyDescriptor(o, 'g').get, setter: Object.getOwnPropertyDescriptor(o, 'g').set, arrow: o.arrow, rest: o.rest, dflt: o.dflt, gen: o.gen, async: o.as, agen: o.ag, bound, twice, thrice, proxy, trap,
  Base, Field, Deep, Arr, Err, Null, Gives, Nothing, Twice, Old, OfOld, max: Math.max, String, Array, Object, Number, Date: Date.UTC, Map, push: Array.prototype.push, boundClass: Deep.bind(null, 'x'), boundOld: Old.bind(5, 6), notOne: 5, none: undefined, obj: {}, text: 'abc' };
const many = Array.from({ length: 300 }, (_, i) => i);
const ways = {
  plainly: (f, a) => { switch (a.length) { case 0: return f(); case 1: return f(a[0]); case 2: return f(a[0], a[1]); case 3: return f(a[0], a[1], a[2]); default: return f(...a); } },
  method: (f, a) => { const q = { f, z: 1 }; switch (a.length) { case 0: return q.f(); case 2: return q.f(a[0], a[1]); default: return q.f(...a); } },
  call: (f, a) => Function.prototype.call.call(f, { t: 1 }, ...a),
  apply: (f, a) => Reflect.apply(f, [7], a),
  applied: (f, a) => typeof f === 'function' ? f.apply(9, a) : f(),
  new: (f, a) => { switch (a.length) { case 0: return new f(); case 2: return new f(a[0], a[1]); default: return new f(...a); } },
  construct: (f, a) => Reflect.construct(f, a),
  other: (f, a) => Reflect.construct(f, a, Map),
  otherBound: (f, a) => Reflect.construct(f, a, bound),
  template: (f, a) => f`x${a[0]}y`,
  map: (f, a) => a.slice(0, 3).map(f),
  mapThis: (f, a) => a.slice(0, 3).map(f, { mine: 1 }),
  sort: (f, a) => a.slice(0, 3).sort(f),
  replace: (f, a) => 'a-b-c'.replace(/-/g, f),
  text: (f, a) => String({ toString: f, valueOf: undefined }),
  prim: (f, a) => +{ [Symbol.toPrimitive]: f },
  getter: (f, a) => Object.defineProperty({ w: 1 }, 'x', { get: f }).x,
  setter: (f, a) => { Object.defineProperty({ w: 1 }, 'x', { set: f }).x = a[0]; },
  iterator: (f, a) => { const l = []; for (const x of { [Symbol.iterator]: f }) { l.push(x); if (l.length > 2) break; } return l; },
  spread: (f, a) => [...{ [Symbol.iterator]: () => ({ next: f }) }],
  json: (f, a) => JSON.stringify({ toJSON: f }),
  instance: (f, a) => ({}) instanceof f,
  hasInstance: (f, a) => ({}) instanceof { [Symbol.hasInstance]: f },
  from: (f, a) => Array.from({ length: 2 }, f),
  reduce: (f, a) => [1, 2, 3].reduce(f),
  then: (f, a) => { Promise.resolve(4).then(f).then(x => out('then ' + id(x)), e => out('then threw ' + e.name)); return 'later'; },
  await: (f, a) => { (async () => await { then: f })().then(x => out('await ' + id(x)), e => out('await threw ' + (e && e.name))); return 'later'; },
};
const late = [];
function out(s) { late.push(s); }
function same(f, a) { return ways.plainly(f, a); }
const skip = new Set(['spread', 'iterator']);
const from = 0, upto = 99, first = 0, last = 99; // some of the ways and kinds only, to look for something
function run(round) {
  for (const w of Object.keys(ways).slice(from, upto)) for (const k of Object.keys(kinds).slice(first, last)) for (const a of [[], [1], ['p', 'q'], [1, 2, 3], many]) {
    if (a.length === 1 || a.length === 3) { if (w !== 'plainly' && w !== 'new' && w !== 'apply') continue; }
    if (skip.has(w) && !(k === 'gen' || k === 'arrow' || k === 'notOne' || k === 'Base')) continue;
    if (w === 'spread' && (k === 'arrow' || k === 'gen')) continue;
    if (k === 'agen' && w === 'iterator') continue;
    log.length = 0; let r;
    try { const x = ways[w](kinds[k], a); r = 'gives ' + id(x); if (x && typeof x === 'object' && k === 'gen' && typeof x.next === 'function') r += ' ' + JSON.stringify([x.next(3), x.next(4), x.next(5)]); }
    catch (e) { r = 'throws ' + (e && e.name) + (e && typeof e.message === 'string' && !/Cannot read|undefined or null/.test(e.message) && (w === 'plainly' || w === 'new' || w === 'construct') ? ': ' + e.message.replace(/^.* is not a (function|constructor)/, '… is not a $1') : ''); }
    if (round) console.log(w, k, a.length, r, log.join('; '));
  }
}
run(0); run(0); run(1);
const d = new Deep(1, 2);
console.log(d.hi(), d.p, Field.has(d), Field.has({}), d.x, Deep.make().deep, new Arr(1, 2, 3).sum(), Arr.from([4, 5]).sum(), new Arr(1, 2).map(x => x * 2) instanceof Arr);
setTimeout(() => { console.log(late.length); let n = 0; for (const s of late.slice(-140)) console.log(++n, s); }, 0);
