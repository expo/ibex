// new Map(x), new Set(x) and the weak ones: from everything, with methods that the program has changed, and errors at every point.
const say = (...x) => console.log(...x);
const attempt = (what, f) => { try { const x = f(); say(what, "gives", x instanceof Map || x instanceof Set ? [...x].join("|") : String(x)); } catch (e) { say(what, "throws", e instanceof Error ? e.name + ": " + e.message : String(e)); } };
const given = (list, log, end = () => ({ done: true })) => { let i = 0; return { [Symbol.iterator]() { return this; }, next() { log.push("next"); return i < list.length ? { value: list[i++], done: false } : end(); }, return() { log.push("return"); return {}; } }; };
{ // from what there is
	attempt("text", () => new Set("hello")); attempt("wide", () => new Set("a😀b😀漢")); attempt("typed", () => new Set(new Uint8Array([3, 1, 3]))); attempt("floats", () => new Set(new Float64Array([-0, NaN, NaN, 0.5])));
	attempt("holes", () => new Set([1, , 1, , 3])); attempt("arguments", () => (function () { return new Set(arguments); })(5, 6, 5)); attempt("nothing", () => new Set(null)); attempt("undefined", () => new Map(undefined)); attempt("generator", () => new Map((function* () { yield [1, 2]; yield { 0: "a", 1: "b" }; yield [-0, 0]; })()));
	attempt("short entries", () => new Map([[], [1], [2, 3, 4]])); attempt("texts as entries", () => new Map([new String("ab"), "cd"])); attempt("a number", () => new Set(5)); attempt("an object", () => new Map({})); attempt("a function", () => new Set(() => 1));
	attempt("set of map", () => new Set(new Map([[1, 2], [3, 4]])).size); attempt("map of set", () => new Map(new Set([[1, 2], [1, 3]]))); attempt("map of map", () => new Map(new Map([[1, 2], [NaN, 4]]))); attempt("map of numbers", () => new Map(new Set([1])));
	attempt("typed entry", () => new Map([new Uint8Array([7, 8]), new BigInt64Array([1n, 2n])])); attempt("entry is a function", () => new Map([Object.assign(() => 1, { 0: "x", 1: "y" })])); attempt("symbol", () => new Map([Symbol("q")])); attempt("null entry", () => new Map([null]));
	const p = Array.prototype; p[1] = "from above"; attempt("holes in entries", () => new Map([[1, , 3]])); delete p[1];
}
{ // sizes: many of the same, many of others
	for (const n of [0, 1, 4, 5, 8, 9, 16, 17, 63, 64, 65, 1000, 5000]) { const l = Array.from({ length: n }, (_, i) => i); const s = new Set(l), t = new Set(l.map((i) => i % 10)), m = new Map(l.map((i) => [i >> 1, i])), c = new Set(s), d = new Map(m); s.delete(1); d.set("more", 1); let ok = true; for (const i of l) ok = ok && c.has(i) && m.get(i >> 1) >= i; say(n, s.size, t.size, m.size, c.size, d.size, new Set(s).size, ok); }
	const h = new Set(Array.from({ length: 100 }, (_, i) => i)); for (let i = 0; i < 97; i++) h.delete(i); const c = new Set(h); c.add(0); say([...c].join(), new Set(new Set()).size, new Map(new Map()).set(1, 1).size);
}
{ // errors on the way: the iterator hears of those that aren't its own
	for (const [name, list, end] of [["good", [[1, 2]]], ["bad entry", [[1, 2], 5, [3, 4]]], ["getter", [{ get 0() { throw "zero"; } }]], ["second", [{ 0: 1, get 1() { throw "one"; } }]], ["next throws", [[1, 2]], () => { throw "next"; }], ["no object", [[1, 2]], () => 7], ["done throws", [], () => ({ get done() { throw "done"; } })], ["value throws", [], () => ({ get value() { throw "value"; } })]]) {
		const log = []; attempt(name, () => new Map(given(list, log, end))); say("  ", log.join());
	}
	const log = []; const it = given([5, 6], log); it.return = () => { log.push("return"); throw "from return"; }; attempt("return throws too", () => new Map(it)); say(log.join());
	attempt("return is no function", () => { const it = given([5], []); it.return = 5; return new Map(it); });
	attempt("no iterator", () => new Map({ [Symbol.iterator]() { return 5; } })); attempt("not callable", () => new Map({ [Symbol.iterator]: 5 })); attempt("next missing", () => new Set({ [Symbol.iterator]() { return {}; } }));
	attempt("getter of iterator", () => new Set({ get [Symbol.iterator]() { throw "got"; } })); attempt("array entry with getter", () => { const a = [1, 2]; Object.defineProperty(a, 1, { get() { return "got"; } }); return new Map([a]); });
}
{ // subclasses, new.target, prototypes
	class M extends Map { set(k, v) { return super.set(k, v + "!"); } } class S extends Set { add(x) { return super.add(x * 2); } } class P extends Map {}
	const m = new M([[1, 2], [3, 4]]), s = new S([1, 2]), p = new P([[1, 2]]); say([...m].join("|"), [...s].join(), p.get(1), m instanceof M, p.constructor.name, Object.prototype.toString.call(p), [...new P(p)].join());
	attempt("a Map that is a Set", () => Object.getPrototypeOf(Reflect.construct(Map, [], Set)) === Set.prototype);
	attempt("other new.target", () => Object.getPrototypeOf(Reflect.construct(Map, [], Date)) === Date.prototype);
	function F() {} F.prototype = 5; attempt("prototype is a number", () => Object.getPrototypeOf(Reflect.construct(Set, [], F)) === Set.prototype);
	attempt("prototype throws", () => Reflect.construct(Map, [], Object.defineProperty(function () {}.bind(), "prototype", { get() { throw "proto"; } })));
	class G extends Map { get set() { say("asked for set"); return Map.prototype.set; } } say(new G([[1, 2], [3, 4]]).size, new G().size, new G(null).size);
	class N extends Map { constructor(x) { super(x); this.extra = this.size; } } say(new N([[1, 2]]).extra); m.x = 5; say(m.x, Object.keys(m).join(), m.size);
	say(Map[Symbol.species] === Map, Set[Symbol.species] === Set, P[Symbol.species] === P, Object.getOwnPropertyDescriptor(Map, Symbol.species).get.name);
}
{ // what counts is the method that is there when it is called, and it is asked for once
	const set = Map.prototype.set, add = Set.prototype.add; let calls = 0;
	Map.prototype.set = function (k, v) { calls++; return set.call(this, k, v); }; say(new Map([[1, 2], [3, 4]]).size, new Map(new Map([[1, 2]])).size, calls); 
	Map.prototype.set = function (k, v) { calls++; Map.prototype.set = set; return set.call(this, k, "first"); }; say([...new Map([[1, 2], [3, 4]])].join("|")); Map.prototype.set = set;
	Set.prototype.add = function (x) { calls++; add.call(this, x + 1); return 5; }; say([...new Set([1, 2])].join(), [...new Set(new Set([7]))].join()); Set.prototype.add = 7; attempt("add is a number", () => new Set([1])); attempt("and nothing to add", () => new Set().size); delete Set.prototype.add; attempt("no add", () => new Set([])); Set.prototype.add = add;
	Map.prototype.set = {}; attempt("set is an object", () => new Map([])); Map.prototype.set = set; attempt("adder throws", () => { const log = []; const S = class extends Set { add(x) { if (x > 1) throw "at " + x; return super.add(x); } }; try { new S(given([1, 2, 3], log)); } finally { say(log.join()); } });
	Set.prototype.add = Map.prototype.set; attempt("the wrong one", () => new Set([1])); Set.prototype.add = add; Object.defineProperty(Set.prototype, "add", { get() { say("add?"); return add; }, configurable: true }); say(new Set([1, 1]).size, new Set().size); Object.defineProperty(Set.prototype, "add", { value: add, writable: true, configurable: true });
}
{ // changed ways of going over things
	const own = Array.prototype[Symbol.iterator]; Array.prototype[Symbol.iterator] = function* () { yield "mine"; }; say([...new Set([1, 2])].length, new Set([1, 2]).has("mine")); Array.prototype[Symbol.iterator] = own;
	const sv = Set.prototype[Symbol.iterator]; Set.prototype[Symbol.iterator] = function () { return ["s"].values(); }; say(new Set(new Set([1, 2])).has("s")); Set.prototype[Symbol.iterator] = sv;
	const P = Object.getPrototypeOf(new Map().entries()), next = P.next; let n = 0; P.next = function () { n++; return next.call(this); }; say(new Map(new Map([[1, 2], [3, 4]])).size, n); P.next = next;
	const m = new Map([[1, 2]]); m[Symbol.iterator] = function* () { yield ["own", 1]; }; say([...new Map(m).keys()].join());
}
{ // the program changes things while a new one is filled
	const src = new Map([[1, 2], [3, 4]]); class D extends Map { set(k, v) { src.delete(3); src.set(k + 100, v); if (src.size > 6) src.clear(); return super.set(k, v); } } say([...new D(src)].join("|"), src.size);
	const l = [[1, 2], [3, 4]]; const e = { get 0() { l.push([9, 9]); return "e"; }, 1: 1 }; l.unshift(e); say([...new Map(l)].join("|"), l.length); const a = [1, 2, 3]; class T extends Set { add(x) { if (a.length < 8) a.push(x + 10); return super.add(x); } } say([...new T(a)].join());
}
{ // weak ones
	const a = {}, b = [], c = () => 1, y = Symbol("free"); const w = new WeakMap([[a, 1], [b, 2], [c, 3], [y, 4]]), v = new WeakSet([a, b, y]); say(w.get(a), w.get(b), w.get(c), w.get(y), w.has({}), v.has(a), v.has(c), v.has(y));
	attempt("weak with a text", () => new WeakMap([["x", 1]])); attempt("registered", () => new WeakSet([Symbol.for("reg")])); attempt("weak entry", () => new WeakMap([5])); attempt("weak null", () => new WeakSet(null)); attempt("well known", () => new WeakSet([Symbol.iterator]).has(Symbol.iterator)); 
	class W extends WeakMap { set(k, v) { return super.set(k, v * 2); } } say(new W([[a, 21]]).get(a)); const ws = WeakSet.prototype.add; WeakSet.prototype.add = function (x) { say("add", typeof x); return ws.call(this, x); }; new WeakSet([a, b]); WeakSet.prototype.add = ws;
}
for (const f of [Map, Set, WeakMap, WeakSet]) attempt(f.name, () => f());
