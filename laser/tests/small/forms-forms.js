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
// Many forms of objects: made step by step, by constructors, from JSON, with more and more properties, with names of all sorts.
const NAMES = []; for (let i = 0; i < 90; i++) NAMES.push('p' + i);
const step = (n, from) => { const o = {}; for (let i = 0; i < n; i++) o[NAMES[(i + from) % 90]] = i; return o; };
for (const n of [0, 1, 3, 4, 5, 8, 9, 16, 17, 31, 32, 33, 63, 64, 65, 80]) { let s = 0; for (let r = 0; r < 12; r++) { const o = step(n, r % 3); s += Object.keys(o).length; for (const k in o) s = (s * 7 + o[k]) | 0; if (r === 11) add(all(o)); } say(n, s, sum); }
function Big(n) { this.a = 1; this.b = 2; this.c = 3; this.d = 4; this.e = 5; for (let i = 0; i < n; i++) this[NAMES[i]] = i; }
function Two(a, b) { this.a = a; this.b = b; } Two.prototype.sum = function () { return this.a + this.b; };
for (let r = 0; r < 40; r++) { const o = new Big(r * 2 % 70); add(all(o)); const t = new Two(r, 1); if (r % 5 === 0) t.more = r; if (r % 7 === 0) delete t.a; if (r === 20) Two.prototype = { sum() { return 'other'; } }; if (r === 30) Two.prototype = { get a() { return 'got'; }, set a(v) { this.kept = v; }, sum() { return this.kept; } }; add(all(t) + show(t.sum()) + (t instanceof Two)); }
say('made', sum);
const swap = []; for (let r = 0; r < 60; r++) { Two.prototype = r % 3 ? swap[r % 3] ??= { id: r, sum() { return this.id; } } : { id: -r, sum() { return this.id + this.b; } }; const t = new Two(1, r); add(show(t.sum()) + show(t.id) + show(t)); } say('swapped', sum);
const texts = []; for (let i = 0; i < 300; i++) { const l = []; for (let j = 0; j <= i % 9; j++) l.push(JSON.stringify(['name', 'v' + (i % 40), '3', '', '__proto__', 'a b', 'ü', 'x', 'y', '01'][(i + j) % 10]) + ':' + (j % 3 ? '"' + i + '"' : i)); texts.push('{' + l.join() + '}'); }
for (let r = 0; r < 4; r++) for (const t of texts) { const o = JSON.parse(t); o.z = r; add(all(o) + show(Object.getPrototypeOf(o) === Object.prototype)); } say('parsed', sum);
const rows = JSON.parse('[' + Array.from({ length: 50 }, (_, i) => '{"id":' + i + ',"name":"n' + i + '","tags":["a","b"],"at":{"x":' + i + ',"y":-0}}').join() + ']'); let s = 0; for (const r of rows) { r.id += 1; r.at.x *= 2; if (r.id % 10 === 0) { r.extra = 1; delete r.name; } s += r.id + r.at.x + r.tags.length; } say(s, show(rows.slice(8, 11), 3), JSON.stringify(rows).length);
// Names that a form doesn't take, or that mean something.
const odd = (k, v) => { const o = { a: 1, b: 2 }; o[k] = v; o.c = 3; return all(o) + (Object.getPrototypeOf(o) === Object.prototype); };
for (const k of ['0', '5', '05', '', '-0', '1e3', '__proto__', 'constructor', 'toString', 'hasOwnProperty', '4294967295', 'NaN', 'length', S1, 1.5, -1, 7, null, true]) say(String(k), odd(k, 9), trying(() => odd(k, { up: 1 })), trying(() => odd(k, null)));
const lit = (i) => ({ a: i, 'b c': 1, 3: 'three', [NAMES[i]]: i, __proto__: i % 2 ? null : { above: i }, get x() { return i; }, d: undefined }); for (let i = 0; i < 6; i++) add(all(lit(i)) + show(lit(i).above)); say('literals', sum);
// A setter, something fixed or a proxy above, which only matters from some moment on.
const base = { }; const child = () => { const c = Object.create(base); c.v = 1; c.w = 2; return c; };
for (let r = 0; r < 30; r++) { if (r === 5) Object.defineProperty(base, 'v', { set(x) { this._v = x * 2; }, get() { return this._v; }, configurable: true }); if (r === 10) Object.defineProperty(base, 'v', { value: 7, writable: false, configurable: true }); if (r === 15) delete base.v; if (r === 20) Object.setPrototypeOf(base, new Proxy({}, { set(t, k, x, self) { return Reflect.defineProperty(self, k, { value: x + '!', writable: true, enumerable: true, configurable: true }); } })); if (r === 25) Object.setPrototypeOf(base, new Uint8Array(4)); add(trying(() => all(child()))); } say('above', sum);
const at = (o) => o.kind + o.size; const poly = []; for (let i = 0; i < 40; i++) { const o = {}; for (let j = 0; j < i % 8; j++) o['q' + j] = j; o.kind = 'k' + i; o.size = i; poly.push(o); } let t = ''; for (let r = 0; r < 3; r++) for (const o of poly) t += at(o); add(t); for (const o of poly) { o.size = 'big'; delete o.kind; } for (const o of poly) t += at(o) + Object.keys(o); say('many', sum, t.length, t.slice(-60));
for (let round = 0; round < 1500; round++) {
  const o = one([() => ({}), () => ({ a: 1 }), () => ({ a: 1, b: 2, c: 3 }), () => new Two(1, 2), () => JSON.parse('{"a":1,"b":2}'), () => Object.create({ up: 1 })])();
  const n = luck(14); for (let i = 0; i < n; i++) { const k = one(['a', 'b', 'c', 'd', 'e', 'f', '1', '0', 'up', S1, '__proto__', 'kept']); switch (luck(9)) { case 0: delete o[k]; break; case 1: Object.defineProperty(o, k, { value: i, enumerable: luck(2) === 0, configurable: true }); break; case 2: try { o[k] = { n: i }; } catch (e) { add(e.name); } break; default: try { o[k] = i; } catch (e) { add(e.name); } } }
  add(all(o)); if (round % 150 === 149) say(round, sum);
}
