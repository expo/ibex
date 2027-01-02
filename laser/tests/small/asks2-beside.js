// Names that small dictionaries, functions, lists and built-in functions have or don't have, while what is above them changes. Each place meets all of them.
const names = ['length', 'name', 'prototype', 'foo', 'bar', 'x', '0', 'constructor', 'toString', 'call', 'push', 'resolve', 'size', 'v', 'lastIndex', 'test', 'global'];
const reads = [o => o.length, o => o.name, o => o.prototype, o => o.foo, o => o.bar, o => o.x, o => o[0], o => o.constructor, o => o.toString, o => o.call, o => o.push, o => o.resolve, o => o.size, o => o.v, o => o.lastIndex, o => o.test, o => o.global];
const ids = new Map(), id = f => { if (!ids.has(f)) ids.set(f, ids.size); return ids.get(f); };
const say = x => x === null || x === undefined || typeof x !== 'object' && typeof x !== 'function' ? typeof x + String(x) : typeof x === 'function' ? 'fn' : Array.isArray(x) ? 'list' + x.length : 'obj' + Object.keys(x).join();
let sum = 0, count = 0; const show = [];
const note = s => { for (let i = 0; i < s.length; i++) sum = Math.imul(sum, 31) + s.charCodeAt(i) | 0; count++; };
let seed = 99; const rnd = n => ((seed = Math.imul(seed, 1103515245) + 12345 >>> 0) >>> 9) % n;
const shared = { shared: 1 }, bare = Object.create(null), above = { v: 'above' }, more = Object.create(above);
function given() {}
const make = [
	() => ({}), () => { const o = {}; o['x'] = 1; return o; }, () => Object.create(shared), () => Object.create(bare), () => Object.create(more), () => Object.create(null),
	() => { const o = Object.create(more); for (let i = rnd(9); i--;) o['k' + i] = i; return o; }, () => { const o = Object.create(more); o.v = 'own'; o.foo = 1; delete o.v; return o; }, () => { const o = Object.create(more); o.a = 1; o.foo = 2; delete o.a; o.v = undefined; return o; },
	() => function one(a, b) {}, () => () => 1, () => { const f = function () {}; f.foo = 'mine'; return f; }, () => { const f = (a, b, c) => a; f.v = 1; delete f.name; return f; }, () => { const f = function gone() {}; delete f.length; f.x = 0; return f; },
	() => Object.setPrototypeOf(function put() {}, more), () => Object.setPrototypeOf(() => 1, more), () => Object.setPrototypeOf(Object.assign(function () {}, { x: 5 }), shared), () => class { static v = 3; }, () => class Named { static length = 'own'; static size() {} }, () => function* () {}, () => async () => 1, () => given.bind(null, 1),
	() => [1, 2], () => Object.assign([3], { foo: 'list' }), () => Object.assign([], { v: undefined, x: 1 }), () => Object.setPrototypeOf(Object.assign([4, 5, 6], { bar: 1 }), more), () => Object.setPrototypeOf(Object.assign([7], { bar: 1 }), shared), () => Object.setPrototypeOf([8, 9], more), () => Object.setPrototypeOf(Object.assign([1], { q: 1 }), null),
	() => Promise, () => Math.max, () => Object, () => Array, () => String.prototype.at, () => Map, () => Symbol, () => new Map([[1, 2]]), () => 'text', () => 7, () => /x/, () => new Error('e'), () => Object.assign(new Date(0), { v: 'date' }), () => new String('boxed'),
	() => Object.assign(/y/g, { v: 'r', lastIndex: 3 }), () => Object.setPrototypeOf(/z/y, more), () => { const r = new RegExp('q', 'g'); r.lastIndex = rnd(5); return r; }, () => { class R extends RegExp { get v() { return 'sub'; } } return new R('a', 'g'); },
	() => ({ get v() { return 'got'; }, set foo(x) { } }), () => { const o = {}; Object.defineProperty(o, 'v', { value: 'hidden' }); return o; }, () => ({ __proto__: more, x: 1 }), () => ({ __proto__: { __proto__: more, foo: 4 }, name: 'n' }),
];
const change = [
	() => { above.v = rnd(9); }, () => { delete above.v; }, () => { above.foo = 'f' + rnd(9); }, () => { delete above.foo; }, () => { more.length = rnd(9); }, () => { delete more.length; }, () => { Object.defineProperty(above, 'bar', { get() { return this === above ? 0 : typeof this; }, configurable: true }); }, () => { delete above.bar; },
	() => { shared.name = 'sh' + rnd(5); }, () => { delete shared.name; }, () => { Object.setPrototypeOf(shared, rnd(2) ? more : Object.prototype); }, () => { bare.size = rnd(3); }, () => { delete bare.size; }, () => { shared.prototype = 1; }, () => { delete shared.prototype; },
	() => { Function.prototype.foo = 'F' + rnd(5); }, () => { delete Function.prototype.foo; }, () => { Array.prototype.v = 'A'; }, () => { delete Array.prototype.v; }, () => { Object.prototype.bar = 'O' + rnd(5); }, () => { delete Object.prototype.bar; }, () => { Promise.foo = 'P'; }, () => { delete Promise.foo; }, () => { given.x = rnd(4); }, () => { RegExp.prototype.v = 'R' + rnd(4); }, () => { delete RegExp.prototype.v; }, () => { above.lastIndex = 'L'; }, () => { above.test = given; }, () => { delete above.test; }, () => { RegExp.prototype.foo = 1; }, () => { delete RegExp.prototype.foo; },
];
const get = (o, i) => { try { return reads[i](o); } catch (e) { return e.constructor.name; } };
for (let round = 0; round < 40; round++) {
	const all = make.map(f => f());
	for (let i = 0; i < 700; i++) {
		const j = rnd(all.length), k = rnd(names.length), o = all[j], x = get(o, k), y = o[names[k]];
		const s = say(x); note(j + names[k] + s);
		if (!Object.is(x, y) && !(names[k] === 'bar')) show.length < 20 && show.push('differs ' + j + ' ' + names[k] + ' ' + s + ' ' + say(y));
		const h = Object(o); let q = h, there = false, z; for (; q; q = Object.getPrototypeOf(q)) if (Object.hasOwn(q, names[k])) { there = true; const d = Object.getOwnPropertyDescriptor(q, names[k]); z = d.get ? d.get.call(o) : d.value; break; }
		if (say(z) !== s || there !== names[k] in h) show.length < 20 && show.push('wrong ' + j + ' ' + names[k] + ' ' + s + ' ' + say(z) + ' ' + there);
		if (rnd(6) === 0) change[rnd(change.length)]();
	}
	if (round % 8 === 7) console.log(round, sum, count);
}
console.log(show.join('\n'));
