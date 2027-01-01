// Names that are odd: private ones with letters beyond Latin-1, numbers that aren't indices, symbols, and names in each order.
'use strict';
class A { #é = 1; #名 = 2; #ж() { return this.#名; } static #ß = 5; get #ö() { return this.#é + 10; } set #ö(v) { this.#é = v; }
  static has(o) { return #名 in o && #ж in o && #é in o; } all() { return [this.#é, this.#名, this.#ж(), this.#ö, A.#ß]; } put(v) { this.#ö = v; this.#名++; return this; } }
const a = new A(); console.log(Object.keys(a), Reflect.ownKeys(a), JSON.stringify(a), a.all(), a.put(7).all(), A.has(a), A.has({}));
console.log(Reflect.ownKeys(A), Object.getOwnPropertyNames(A.prototype), { ...a }, a);
Object.freeze(a); console.log(a.put(1).all(), Object.isFrozen(a)); a.constructor.prototype.extra = 1; console.log(a.extra, a.put(2).all());
const p = new Proxy(a, {}); try { p.all(); } catch (e) { console.log(e.name, e.message); } try { A.prototype.all.call(null); } catch (e) { console.log(e.name, e.message); }
class B { constructor(o) { return o; } } class C extends B { #名 = 'in another'; static get(o) { return o.#名; } static put(o, v) { o.#名 = v; } }
for (const o of [{}, [], { a: 1 }, [1, 2], () => 1, new Map(), a, p, Object.freeze({ z: 1 }), Object.create(null), new Date(0), /x/, new Uint8Array(1), new Error('e')]) { new C(o); C.put(o, C.get(o) + '!'); let twice = ''; try { new C(o); } catch (e) { twice = e.name + ' ' + e.message; } console.log(C.get(o), Reflect.ownKeys(o).filter(k => k !== 'stack').length, JSON.stringify(o) === undefined, twice); }
const o = { b: 1, 2: 'two', a: 2, 1: 'one', '-1': 0, '01': 1, '1.5': 2, 4294967294: 'last', 4294967295: 'no index', '名': 3, [Symbol('s')]: 4, 0: 'zero' };
console.log(Reflect.ownKeys(o).map(String).join(), Object.keys(o).join(), JSON.stringify(o)); for (const k in o) if (o[k] === undefined) console.log('?', k);
delete o[2]; o[2] = 'again'; delete o.b; o.b = 'last'; o[3] = 1; console.log(Reflect.ownKeys(o).map(String).join());
const t = new Uint8Array(2); for (const k of ['-0', '1.5', 'NaN', 'Infinity', '-Infinity', '1e3', '1e21', '01', '+1', '2', '-1', '4294967295', 'x']) { t[k] = 5; console.log(k, t[k], k in t, Object.hasOwn(t, k), Reflect.set(t, k, 1), Reflect.deleteProperty(t, k), Reflect.defineProperty(t, k, { value: 1, writable: true, enumerable: true, configurable: true })); }
console.log(Reflect.ownKeys(t).join(), Object.create(t)['1.5'], Reflect.set(Object.create(t), '7', 1), Reflect.ownKeys(Object.create(t)));
const s = Object('hé'); s.x = 1; s[5] = 2; console.log(Reflect.ownKeys(s).join(), s[1], s.length, Reflect.set(s, 1, 'x'), Reflect.set(s, 'length', 1), delete s.x, Reflect.deleteProperty(s, 0), Reflect.defineProperty(s, 0, { value: 'h' }), Reflect.defineProperty(s, 0, { value: 'x' }), s);
{ const o = {}; o.ā = 1; o.Ăb = 2; o['ȁ'] = 3; o.ā++; class D { ā = 5; static Ă = 6; get() { return this.ā; } } console.log(o, o.ā, 'ā' in o, Object.keys(o).join(), new D().get(), D.Ă, Object.keys(new D()).join(), JSON.stringify(new D()), delete o.ā, Object.keys(o).length); }
