'use strict';
// Setters, getters and traps that general code comes to, of classes, plain objects, things that have lost their form, and things that change their rules on the way.
const g = globalThis, out = [];
const call = (name, ...a) => { let r; try { r = g['t_' + name](...a) } catch (e) { r = e.name + ' ' + (e instanceof TypeError ? '' : e.message) } out.push(name + ' ' + JSON.stringify(r)) };
g.t_set = (o, v) => { o.on = v; return o.on }; g.t_get = o => o.on; g.t_add = (o, v) => o.on += v; g.t_more = o => [o.on++, ++o.on]; g.t_deep = (o, v) => { o.s.on = v; return [o.s.on, o.s.f] };
g.t_or = (o, v) => { o.on ||= v; o.on &&= v + 1; o.on ??= 3; return o.on }; g.t_field = (o, v) => { o.f = v; return o.f };
class A { #f = 0; get on() { return this.#f } set on(v) { this.#f = v } }
class B { f = 0; get on() { return this.f } set on(v) { this.f = v } }
class C { f = 0; get on() { return (this.f & 1) > 0 } set on(v) { v ? this.f |= 1 : this.f &= ~1 } }
class D extends B { get on() { return super.on + 1 } set on(v) { super.on = v * 2 } }
class E extends B { more = 1 }
class OnlyGet { get on() { return 7 } }
class OnlySet { f = 0; set on(v) { this.f = v } }
class Throws { f = 1; get on() { return this.f } set on(v) { throw new RangeError('no ' + v) } }
class Makes { f = 0; set on(v) { this['x' + v] = v; this.f = { v } } get on() { return Object.keys(this).join() } }
const plain = () => ({ f: 0, get on() { return this.f }, set on(v) { this.f = v } });
const defined = () => Object.defineProperty({ f: 1 }, 'on', { get() { return this.f }, set(v) { this.f = v }, configurable: true });
const above = () => Object.create(plain()), none = () => Object.create(null, { on: { get: () => 'n', set(v) { out.push('none ' + v) } } });
const proxy = () => new Proxy({ f: 0 }, { set(t, k, v, r) { out.push('trap ' + String(k) + ' ' + v); t[k] = v; return v !== 13 }, get(t, k) { return t[k] } });
const over = () => new Proxy(new B(), {}), below = () => Object.create(new Proxy({}, { set(t, k, v, r) { out.push('above ' + k); return Reflect.defineProperty(r, k, { value: v, writable: true, configurable: true, enumerable: true }) } }));
const fixed = () => Object.freeze(plain()), ro = () => Object.defineProperty({}, 'on', { value: 1 }), list = () => Object.defineProperty([1], 'on', { get() { return this.length }, set(v) { this.length = v } }), fun = () => Object.defineProperty(() => 1, 'on', { get: () => 'f', set(v) { out.push('fun ' + v) } });
const makers = { A: () => new A(), B: () => new B(), C: () => new C(), D: () => new D(), E: () => new E(), OnlyGet: () => new OnlyGet(), OnlySet: () => new OnlySet(), Throws: () => new Throws(), Makes: () => new Makes(), plain, defined, above, none, proxy, over, below, fixed, ro, list, fun, map: () => new Map(), text: () => 'abc', number: () => 5, nothing: () => null, empty: () => ({}) };
const all = when => { for (const k in makers) { out.push(when + k); for (const v of [1, 2, 13]) call('set', makers[k](), v); const o = makers[k](); for (const v of [3, 1, 4]) { call('set', o, v); call('add', o, 2); call('or', o, v) } call('more', o); call('get', o); call('deep', { s: makers[k]() }, 5) } };
all('first ');
// objects that have lost their form
for (const k of ['B', 'C', 'D', 'E', 'plain', 'Makes']) { const o = makers[k](); call('field', o, 'text'); call('field', o, { a: 1 }); call('set', o, 1); o.extra = 1; call('set', o, 2); delete o.extra; call('set', o, 'x'); delete o.f; call('set', o, 3); call('deep', { s: o }, 9) }
// the rules change
const b = new B(), d = new D(), e = new E(), a = new A();
const each = s => { out.push(s); for (const o of [b, d, e, a]) { call('set', o, 6); call('get', o) } };
each('before');
Object.defineProperty(B.prototype, 'on', { get() { return 'new ' + this.f }, set(v) { this.f = v + 100 } }); each('another setter');
Object.defineProperty(B.prototype, 'on', { get() { return 'g' }, set: undefined }); each('no setter');
delete B.prototype.on; each('none any more'); b.on = 1;
Object.defineProperty(B.prototype, 'on', { get() { return 'again' }, set(v) { out.push('again ' + v) }, configurable: true }); each('again');
Object.defineProperty(E.prototype, 'on', { set(v) { out.push('nearer ' + v) }, configurable: true }); each('nearer');
Object.setPrototypeOf(E.prototype, null); delete E.prototype.on; each('cut off');
Object.defineProperty(Object.prototype, 'on', { set(v) { out.push('above all ' + v) }, get() { return 'all' }, configurable: true }); each('above all'); call('set', {}, 1); call('set', [], 1); call('set', 5, 1); call('set', 'x', 1); delete Object.prototype.on; each('gone'); call('set', {}, 1);
all('last ');
// what adds up in a loop
g.t_sum = l => { let n = 0; for (const x of l) n += x; return n }; g.t_text = l => { let s = ''; for (const x of l) s += x; return s }; g.t_front = l => { let s = 1; for (const x of l) s = s + x; return s };
for (const l of [[1, true, false], [true, 'a', 1], [null, undefined, 1], ['a', null, true, 1.5, -0], [1, 'a', {}, []], [1, 2, 3], [{ valueOf: () => 4 }, 1]]) { call('sum', l); call('text', l); call('front', l) }
for (const l of [[1n, 2n], [Symbol('x')], [1, 1n]]) { call('front', l); try { call('text', l) } catch (e) { out.push(e.name) } }
console.log(out.join('\n'));
