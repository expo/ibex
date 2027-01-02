// Private names on all kinds of objects, as a constructor can return anything. Then the same places read, write and ask; also variables that functions have captured, global names and texts that grow.
class Give { constructor(o) { return o; } }
class Stamp extends Give {
	#x = 1; #y; #z = [1];
	#m() { return 'm' + typeof this; }
	get #g() { return this.#x; } set #g(v) { this.#y = v; }
	static read(o) { return o.#x; } static write(o, v) { o.#x = v; } static has(o) { return #x in o; } static late(o) { return o.#y; } static set(o, v) { o.#y = v; return o.#y; } static list(o) { o.#z.push(o.#x); return o.#z.length; }
	static call(o) { return o.#m(); } static get(o) { return o.#g; } static put(o, v) { o.#g = v; } static add(o) { return o.#x++ + ++o.#x; } static or(o, v) { o.#y ??= v; o.#x &&= v; }
}
class Plain { constructor(n) { this.n = n; } }
class Own { #x; a = 1; constructor(v) { this.#x = v; if (v > 2) this.extra = v; } static read(o) { return o.#x; } static bump(o) { return o.#x += 1; } }
class Sub extends Own { #x = 's'; both() { return this.#x + Own.read(this); } }
const more = { up: 1 }, make = [
	() => ({}), () => ({ a: 1 }), () => [1, 2], () => Object.assign([1], { q: 2 }), () => function f() {}, () => () => 1, () => class {}, () => new Map([[1, 2]]), () => new Set([1]), () => new Uint8Array(3), () => new Date(0), () => /x/g, () => new Error('e'), () => new String('ab'),
	() => new Plain(1), () => new Own(1), () => new Own(5), () => new Sub(2), () => Object.create(more), () => Object.create(null), () => new Proxy({}, {}), () => Promise.resolve(1), () => (function () { return arguments; })(1, 2), () => Symbol.prototype, () => Math, () => new Boolean(false),
	() => { const o = {}; for (let i = 0; i < 12; i++) o['k' + i] = i; return o; }, () => (function* () {})(), () => new WeakMap(), () => Object(1n), () => Object.freeze({ f: 1 }), () => Object.freeze([1]), () => Object.preventExtensions(new Plain(2)), () => Object.seal(new Map()),
	() => 5, () => 'text', () => null, () => undefined, () => true, () => Symbol.iterator, () => 7n,
];
let sum = 0, seed = 5; const rnd = n => ((seed = Math.imul(seed, 1103515245) + 12345 >>> 0) >>> 9) % n, note = s => { for (let i = 0; i < s.length; i++) sum = Math.imul(sum ^ s.charCodeAt(i), 16777619) | 0; };
const say = x => typeof x === 'object' && x !== null ? Array.isArray(x) ? 'list' + x.length : 'obj' : typeof x === 'function' ? 'fn' : typeof x === 'symbol' ? 'sym' : typeof x + x;
const tries = (f, a, b) => { try { return say(f(a, b)); } catch (e) { return e.constructor.name; } };
const does = [Stamp.read, Stamp.write, Stamp.has, Stamp.late, Stamp.set, Stamp.list, Stamp.call, Stamp.get, Stamp.put, Stamp.add, Stamp.or, Own.read, Own.bump], out = [];
const values = [1, 2.5, 't', null, undefined, true, 3n, [1], more];
for (let round = 0; round < 60; round++) {
	const all = make.map((f, i) => { const o = f(); if (rnd(3) > 0) try { if (Object(o) === o && !Object.isFrozen(o)) new Stamp(o); } catch (e) { note(e.constructor.name + i); } return o; });
	for (let i = 0; i < 500; i++) {
		const n = rnd(all.length), k = rnd(does.length), o = all[n]; note(n + ' ' + k + tries(does[k], o, values[rnd(values.length)]) + tries(Stamp.read, o));
		if (rnd(20) === 0 && Object(o) === o && !Array.isArray(o)) try { [o => { o.new1 = 1; }, o => { delete o.a; }, o => { delete o.new1; }, o => Object.setPrototypeOf(o, more), o => { o['c' + rnd(20)] = 1; }][rnd(5)](o); } catch (e) { note(e.constructor.name); }
		if (rnd(60) === 0) try { new Stamp(o); } catch (e) { note('twice ' + e.constructor.name + n); }
	}
	if (round % 10 === 9) out.push(round + ' ' + sum);
}
out.push(new Sub(3).both(), Own.bump(new Own(41)));
// Variables that a function has captured hold all sorts of things, one after the other, and can be read too early.
function cells() { let a = 1, b = 'b', c; const set = v => { a = v; c = [a, b]; }, get = () => a, early = () => late, next = () => { b += a; return b.length; }; const before = tries(early); let late = 5; return { set, get, next, before, early, both: () => c }; }
for (let i = 0; i < 300; i++) { const c = cells(); note(c.before + tries(c.early)); for (let j = 0; j < 4; j++) { const v = values[rnd(values.length)]; c.set(v); note(say(c.get()) + tries(c.next) + tries(c.both)); } }
out.push('cells ' + sum);
// Global names that come and go.
const asks = [() => gone, () => typeof gone, () => globalThis.gone, () => 'gone' in globalThis, () => Infinity, () => parseInt === globalThis.parseInt];
for (let i = 0; i < 400; i++) { for (const f of asks) note(tries(f)); const w = rnd(4); if (w === 0) { delete globalThis.gone; globalThis.gone = values[rnd(values.length)]; } else if (w === 1) delete globalThis.gone; else if (w === 2) Object.defineProperty(globalThis, 'gone', { get() { return 'got' + i; }, configurable: true }); else globalThis['other' + i] = i; }
out.push('globals ' + sum);
// Texts: templates of anything, and one that grows while others look at it.
let grown = '', views = []; const join = (a, b) => a + b, tell = (a, b, c) => `${a}<${b}>${c}`, more2 = { toString() { grown += '!'; return 'o'; }, valueOf() { return 4; } };
for (let i = 0; i < 3000; i++) { const v = [...values, more2, Symbol.iterator][rnd(11)], w = [...values, more2][rnd(10)]; if (i % 7 === 0) views.push(grown); grown += i % 3 ? 'x' + i : 'é'; note(tries(join, v, w) + tries(tell, v, i, w) + tries((a, b) => { a += b; a += b; return a; }, v, w)); if (i % 11 === 0) note(tries(join, views[rnd(views.length)], 'y')); }
let same = true; for (const v of views) same &&= grown.startsWith(v); out.push('texts ' + sum + ' ' + grown.length + ' ' + same);
console.log(out.join('\n'));
