// Something above an object gets a setter, a getter, a fixed value or a proxy only after a place has written to such objects many times.
const out = [];
class Box { constructor(n) { this.n = n; } }
const above = {
	func: () => function f() {}, arrow: () => () => 1, list: () => [1, 2], extra: () => Object.assign([1], { q: 1 }), box: () => new Box(3), literal: () => ({ a: 1, b: 2 }),
	dictionary: () => { const d = {}; for (let i = 0; i < 20; i++) d['k' + i] = i; return d; }, map: () => new Map(), klass: () => class { static s = 1; }, nothing: () => Object.create(null),
	typed: () => new Uint8Array(2), date: () => new Date(0), error: () => new Error('e'), regexp: () => /x/, boxed: () => new String('ab'), bound: () => above.func().bind(null),
	made: () => Object.create(Object.create({ z: 1 })), generator: () => (function* () {})(), symbol: () => Object(Symbol.iterator), native: () => Math.max.bind(Math), frozen: () => Object.freeze({ a: 1 }),
};
function put(o, x) { o.foo = x; }
function puts(o, k, x) { o[k] = x; }
function get(o) { return o.foo; }
function gets(o, k) { return o[k]; }
function has(o, k) { return k in o; }
const later = {
	setter: (p, log) => Object.defineProperty(p, 'foo', { set(x) { log.push('set ' + x); }, get() { return 'got'; }, configurable: true }),
	fixed: p => Object.defineProperty(p, 'foo', { value: 'fixed', writable: false, configurable: true }),
	plain: p => { p.foo = 'plain'; },
	getter: p => Object.defineProperty(p, 'foo', { get() { return 'only'; }, configurable: true }),
	proto: (p, log) => Object.setPrototypeOf(p, { set foo(x) { log.push('up ' + x); }, get foo() { return 'above'; } }),
};
for (const kind of Object.keys(above)) for (const how of Object.keys(later)) for (const deep of [false, true]) {
	const log = [], p = above[kind](), q = deep ? Object.create(p) : p;
	const make = () => Object.create(q);
	for (let i = 0; i < 30; i++) {
		const o = make(); put(o, i); if (get(o) !== i) log.push('lost');
		const u = make(); puts(u, 'foo', i); if (gets(u, 'foo') !== i) log.push('lost too');
		const e = make(); if (get(e) !== undefined || gets(e, 'foo') !== undefined || has(e, 'foo')) log.push('there');
	}
	try { later[how](p, log); } catch (e) { log.push(e.constructor.name); }
	for (let i = 0; i < 3; i++) {
		for (const f of [put, (o, x) => puts(o, 'foo', x)]) {
			const o = make();
			try { f(o, i); } catch (e) { log.push(e.constructor.name); }
			log.push(String(get(o)), String(gets(o, 'foo')), has(o, 'foo'), Object.hasOwn(o, 'foo'));
		}
	}
	out.push(kind + ' ' + how + ' ' + deep + ': ' + log.join(' '));
}
console.log(out.join('\n'));
