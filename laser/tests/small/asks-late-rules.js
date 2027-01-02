// The same places read, write, ask and delete in many objects of a sort. Then a rule changes, on one object or on what is above all of them, and they do it again.
const out = [], names = ['foo', 'bar', 'n', 'length', 'name', 'size', 'constructor', '0', 'zip'];
const say = x => typeof x === 'function' ? 'fn' : typeof x === 'symbol' ? 'sym' : x !== null && typeof x === 'object' ? 'obj' : Object.is(x, -0) ? '-0' : String(x);
const tries = f => { try { return say(f()); } catch (e) { return e.constructor.name; } };
class Base { constructor(n) { this.n = n; if (n & 1) this.foo = n; } bar() { return 1; } get zip() { return this.n; } }
class More extends Base { constructor(n) { super(n); this.own = n; if (n & 2) this.bar = n; } get size() { return 7; } }
const sorts = {
	base: n => new Base(n), more: n => new More(n), literal: n => n & 1 ? { n, foo: n } : { n }, wide: n => ({ n, foo: undefined, bar: n / 2, zip: 'z' }), list: n => [n, n + 1], texts: n => ['a', 'b' + n],
	func: n => function name(a, b) { return n; }, arrow: n => () => n, map: n => new Map([[n, n]]), set: n => new Set([n]), typed: n => new Float64Array(n + 1), date: n => new Date(n), regexp: n => new RegExp('a' + n),
	error: n => new Error('e' + n), boxed: n => new String('t' + n), number: n => new Number(n), klass: n => class K { static foo = n; }, bare: n => Object.assign(Object.create(null), { n }), child: n => Object.create({ foo: n }),
	args: n => (function () { return arguments; })(n, 2), promise: n => Promise.resolve(n), word: n => 't' + n, num: n => n + .5, bool: n => n > 2, big: n => BigInt(n), sym: n => Symbol.iterator, proxy: n => new Proxy({ n }, {}), nothing: n => n & 1 ? null : undefined,
};
const reads = [o => o.foo, o => o.bar, o => o.n, o => o.length, o => o.name, o => o.size, o => o.constructor === Object, o => o[0], o => o.zip];
const writes = [(o, x) => { o.foo = x; }, (o, x) => { o.bar = x; }, (o, x) => { o.n = x; }, (o, x) => { o.length = x; }, (o, x) => { o.name = x; }, (o, x) => { o.size = x; }, (o, x) => { o.constructor = x; }, (o, x) => { o[0] = x; }, (o, x) => { o.zip = x; }];
const read = (o, k) => o[k], write = (o, k, x) => { o[k] = x; }, has = (o, k) => k in o, own = (o, k) => Object.hasOwn(o, k), away = (o, k) => delete o[k], is = (o, c) => o instanceof c;
function look(o, i, x, log) {
	const k = names[i];
	log.push(tries(() => reads[i](o)), tries(() => read(o, k)), tries(() => has(o, k)), tries(() => own(o, k)));
	log.push(tries(() => writes[i](o, x)), tries(() => reads[i](o)), tries(() => write(o, k, x + 1)), tries(() => read(o, k)));
	log.push(tries(() => away(o, k)), tries(() => has(o, k)), tries(() => reads[i](o)), tries(() => is(o, Base)), tries(() => is(o, Object)));
}
const one = {
	freeze: o => Object.freeze(o), seal: o => Object.seal(o), stop: o => Object.preventExtensions(o), fixed: (o, k) => Object.defineProperty(o, k, { value: 5, writable: false, configurable: true, enumerable: true }),
	getter: (o, k) => Object.defineProperty(o, k, { get() { return 'g'; }, configurable: true }), pair: (o, k) => Object.defineProperty(o, k, { get() { return this === o; }, set(x) { }, configurable: true }),
	hidden: (o, k) => Object.defineProperty(o, k, { value: 6, writable: true, enumerable: false, configurable: true }), above: o => Object.setPrototypeOf(o, { foo: 'up', get bar() { return 'up'; } }), none: o => Object.setPrototypeOf(o, null),
	proxied: o => Object.setPrototypeOf(o, new Proxy({}, { get: (t, k) => 'p' + String(k), has: (t, k) => k === 'foo', set: () => true })), away: (o, k) => delete o[k], like: o => Object.setPrototypeOf(o, Base.prototype), kept: o => o,
};
const make = (s, n) => { try { return sorts[s](n); } catch (e) { return 'no ' + e.constructor.name; } };
let sum = 0;
const add = l => { for (const s of l) for (let i = 0; i < s.length; i++) sum = Math.imul(sum ^ s.charCodeAt(i), 16777619) + 1 | 0; };
for (const s in sorts) for (const r in one) {
	const log = [];
	for (let i = 0; i < names.length; i++) for (let n = 0; n < 4; n++) {
		look(make(s, n), i, n * 2, log);
		const o = make(s, n); log.push(tries(() => { one[r](o, names[i]); return 'ok'; }));
		look(o, i, n * 2, log);
	}
	add(log); out.push(`${s} ${r} ${log.length} ${sum >>> 0}`);
}
// What is above them all changes, and goes on changing.
const all = Object.keys(sorts).filter(s => s !== 'proxy' && s !== 'nothing'), protos = [Base.prototype, More.prototype, Object.prototype, Array.prototype, Function.prototype, Map.prototype, String.prototype, Number.prototype, Error.prototype, RegExp.prototype, Date.prototype];
const round = tag => { const log = []; for (const s of all) for (const i of [0, 1, 8]) look(make(s, 3), i, 4, log); for (let i = 0; i < 3; i++) for (const s of all) look(make(s, i), 0, i, log); add(log); out.push(`${tag} ${sum >>> 0}`); };
round('before');
const seen = [];
protos.forEach((p, i) => {
	p.foo = 'plain' + i; round('plain ' + i);
	Object.defineProperty(p, 'foo', { get() { return i; }, set(x) { seen.push(typeof this); }, configurable: true }); round('pair ' + i);
	Object.defineProperty(p, 'foo', { value: i, writable: false, configurable: true }); round('fixed ' + i);
	delete p.foo; round('gone ' + i);
});
class Late { static [Symbol.hasInstance](x) { return x === 1; } }
for (let i = 0; i < 40; i++) sum = sum * 3 + is(1, Late) + is(make('more', 2), i & 1 ? Late : Base) * 2 | 0;
Object.setPrototypeOf(More.prototype, Array.prototype); round('other class above');
Object.freeze(Base.prototype); round('frozen');
out.push(seen.length, seen.filter(x => x === 'object').length, sum >>> 0);
console.log(out.join('\n'));
