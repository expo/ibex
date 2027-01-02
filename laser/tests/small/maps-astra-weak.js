function attempt(f) {
  try { return String(f()); } catch (e) { return e.name; }
}
class R extends WeakRef {}
class F extends FinalizationRegistry {}
class WM extends WeakMap {}
class WS extends WeakSet {}
const registry = new F(() => {}), m = new WM(), s = new WS();
const a = {}, token = Symbol("local"), globalToken = Symbol.for("local");
for (const k of [a, [], () => 1, token, Symbol.iterator, globalToken, 1, 1n, true, null, undefined, "s"]) {
  const q = attempt(() => m.set(k, 42) === m), v = attempt(() => s.add(k) === s);
  const weak = attempt(() => new R(k).deref() === k);
  const reg = attempt(() => registry.register(k, 42, token));
  console.log(q, v, m.get(k), m.has(k), s.has(k), m.delete(k), s.delete(k), weak, reg, registry.unregister(token));
}
console.log(attempt(() => registry.register(a, a)),
            attempt(() => registry.register(a, null, globalToken)),
            attempt(() => registry.unregister(globalToken)));
const keep = [];
for (let i = 0; i < 300; ++i) {
  const k = i % 2 ? { i } : Symbol("item" + i);
  keep.push(k); registry.register(a, i, k); registry.register(a, i + 1, k);
}
let count = 0;
for (const k of keep) count += registry.unregister(k) && !registry.unregister(k) ? 1 : -1;
console.log("tokens", count);
for (const fn of [WeakMap.prototype.get, WeakSet.prototype.has, Map.prototype.get, Set.prototype.add,
                  WeakRef.prototype.deref, FinalizationRegistry.prototype.register]) {
  console.log([m, s, new Map(), new Set(), new R(a), registry, new Proxy(m, {})].map(x => attempt(() => typeof fn.call(x, a))).join());
}
let seen = [];
class Changed extends WeakMap {
  get set() { return function(k, v) { seen.push(v); WeakMap.prototype.set.call(this, k, v + 1); }; }
}
const w = new Changed([[token, 1], [a, 2], [token, 9]]);
console.log(seen.join(), w.get(a), w.get(token));
