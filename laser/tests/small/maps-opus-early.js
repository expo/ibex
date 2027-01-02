// A getter for `set` or `add` gets the new Map or Set before anything is in it, and can put something there.
class M extends Map { get set() { Map.prototype.set.call(this, "first", 0); return Map.prototype.set; } }
class S extends Set { get add() { Set.prototype.add.call(this, "first"); return Set.prototype.add; } }
const show = (what, x) => console.log(what, x.size, JSON.stringify([...x]));
const from = new Map([["a", 1], ["b", 2], ["first", 3]]);
show("map of a map", new M(from));
show("map of entries", new M(from.entries()));
show("map of pairs", new M([["b", 1], ["first", 2]]));
show("map of nothing", new M());
show("set of a set", new S(new Set(["x", "first", "y"])));
show("set of keys", new S(from.keys()));
show("set of a list", new S(["x", "first", "y"]));
const large = new Map(); for (let i = 0; i < 100; i++) large.set(i, -i);
const l = new M(large); console.log(l.size, l.get("first"), l.get(0), l.get(99), [...l.keys()].slice(0, 3).join());
let leaked;
class L extends Set { get add() { leaked = this; return Set.prototype.add; } }
const own = new L({ [Symbol.iterator]() { leaked.has(1); Set.prototype.add.call(leaked, 7); Set.prototype.add.call(leaked, 8); return leaked.values(); } });
show("of itself", own);
// What goes over something, changed by the program: the quick ways have to see it.
const swap = (o, k, f, run) => { const was = Object.getOwnPropertyDescriptor(o, k); let n = 0; o[k] = function (a, b) { n++; return f.call(this, was?.value, a, b); }; try { run(); } catch (e) { console.log(e.name); } was ? Object.defineProperty(o, k, was) : delete o[k]; console.log("asked", n); };
const Lists = Object.getPrototypeOf([].values()), Maps = Object.getPrototypeOf(new Map().keys()), Sets = Object.getPrototypeOf(new Set().keys()), Every = Object.getPrototypeOf(Lists);
const m = new Map([["a", 1], ["b", 2], ["c", 3]]), s = new Set(["a", "b", "z"]), pass = function (was) { return was.call(this); };
swap(Lists, "next", pass, () => { show("list, next", new Map([["x", 1], ["y", 2]])); show("list, next", new Set([1, 2])); show("groupBy", Map.groupBy([1, 2, 3], (x) => x % 2)); });
swap(Maps, "next", pass, () => { show("map, next", new Map(m)); show("entries, next", new Map(m.entries())); show("union with a map", s.union(m)); });
swap(Sets, "next", pass, () => { show("set, next", new Set(s)); for (const f of ["union", "difference", "symmetricDifference", "intersection"]) show(f, s[f](new Set(["a"]))); show("large", new Set(["a"]).difference(s)); });
swap(Every, Symbol.iterator, function () { return ["one", "two"].values(); }, () => { show("iterators", new Set(m.keys())); show("iterators", new Set(new Set([5]).values())); show("groupBy", Map.groupBy(m.keys(), (x) => x)); });
for (const C of [Map, Set]) swap(C.prototype, C === Map ? "set" : "add", function (was, k, v) { return was.call(this, k + "!", v); }, () => { show("changed", new C(C === Map ? m : s)); show("changed", new C(C === Map ? [["q", 1]] : ["q"])); show("nothing", new C()); });
swap(Set.prototype, "has", function (was, k) { return !was.call(this, k); }, () => { show("has", s.intersection(new Set(["a", 1, 2, 3]))); console.log(s.isSubsetOf(new Set([1, 2, 3, 4])), s.isDisjointFrom(new Set([1, 2, 3]))); show("has", new Set(["a"]).difference(s)); });
swap(Set.prototype, "keys", function (was) { return ["a", "b"].values(); }, () => { show("keys", s.union(new Set([9]))); show("keys", s.difference(new Set([9]))); console.log(s.isSupersetOf(new Set([9]))); });
swap(Set.prototype, "values", function (was) { return ["a"].values(); }, () => { show("values", s.union(new Set([9]))); });
{ const it = m.entries(); it.next = () => ({ done: true }); show("own next", new Map(it)); const it2 = s.values(); Object.setPrototypeOf(it2, { [Symbol.iterator]() { return [7][Symbol.iterator](); } }); show("other prototype", new Set(it2)); }
{ const own = new Set([1, 2]); own.keys = () => [3].values(); own.has = () => true; show("own keys", s.union(own)); show("own has", new Set([5, 6]).intersection(own)); Object.defineProperty(own, "size", { value: 0 }); show("own size", new Set([5, 6]).intersection(own)); own[Symbol.iterator] = () => [8].values(); show("own iterator", new Set(own)); }
{ const it = m.entries(), a = new Map(it); console.log(a.size, it.next().done, new Map(it).size); const h = m.entries(); h.next(); show("the rest", new Map(h)); const k = s.values(); show("again", new Set([...new Set(k)])); m.set("d", 4); console.log(it.next().done); }
