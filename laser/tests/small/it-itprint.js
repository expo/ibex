// What an iterator has of its own is seen by everything that looks at objects.
const make = { map: () => new Map([[1, "a"], [2, { b: 1 }]]).entries(), keys: () => new Map([[1, "a"], [2, "b"]]).keys(), set: () => new Set([1, "x"]).values(), pairs: () => new Set([1]).entries(), list: () => [1, 2].values(), text: () => "ab"[Symbol.iterator]() };
const tried = (f) => { try { return f(); } catch (e) { return e.name; } };
for (const name in make) {
  const it = make[name](); console.log(it); it.foo = 1; it[Symbol("s")] = [2]; console.log(it); console.log([it], { it }); it.next(); console.log(it);
  Object.defineProperty(it, "hid", { value: 1 }); Object.defineProperty(it, "got", { get() { return 1; }, enumerable: true }); console.log(it);
  console.log(JSON.stringify(it), JSON.stringify({ ...it }), Object.entries(it).join(";"), Object.assign({}, it).foo, Object.getOwnPropertyNames(it).join(), JSON.stringify(Object.getOwnPropertyDescriptors(it)));
  const m = new Map([[it, 1]]), w = new WeakMap([[it, 2]]); it.more = 3; console.log(m.get(it), w.get(it), [it].includes(it), [it].indexOf(it), it === [it][0], new Set([it, it]).size, typeof it, String(it), it instanceof Iterator, Array.isArray(it));
  let n = ""; for (const k in it) n += k + ";"; console.log(n, it.foo++, it.foo, it?.foo, it["fo" + "o"], "toString" in it, it.toString === Object.prototype.toString, it.constructor === Iterator, Reflect.ownKeys(it).length);
  console.log(tried(() => { it.constructor = 5; return it.constructor; }), tried(() => { it[Symbol.toStringTag] = "Mine"; return String(it); }), tried(() => Object.prototype.propertyIsEnumerable.call(it, "hid")), tried(() => Object.seal(it) === it), Object.isSealed(it), tried(() => { it.foo = 9; return it.foo; }), tried(() => { delete it.foo; return "gone"; }), tried(() => { it.zzz = 1; return "new"; }));
  const o = make[name](); Object.setPrototypeOf(o, { up: "up", get here() { return this === o; } }); console.log(o.up, o.here, o instanceof Iterator, tried(() => o.next()), Object.keys(o).length); Object.setPrototypeOf(o, Object.getPrototypeOf(make[name]())); console.log(tried(() => String([...o])), String(o));
  const q = make[name](); console.log(tried(() => { q.__proto__ = null; return Object.getPrototypeOf(q) === null || q.__proto__ === null; }), tried(() => { const p = make[name](); p.__proto__ = q; return Object.getPrototypeOf(p) === q; }), tried(() => { q.x = 1; const p = Object.create(q); p.x = 2; return [q.x, p.x].join(); }), tried(() => Object.setPrototypeOf(q, Object.create(q))));
}
const a = [].values(), b = [].values(); a.k = 1; console.log(b.k, a.k, tried(() => { a[0] = "zero"; a[1] = "one"; return [a[0], a[1], a.length, Object.keys(a).join()].join(); }), tried(() => { a.length = 3; return [a.length, Object.keys(a).join()].join(); }));
console.log("end");
