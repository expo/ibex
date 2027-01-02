// Built-in iterators are ordinary objects: properties of their own, another prototype, all kinds of locks, and nothing changes in where they are.
const make = {
  map: () => new Map([[1, "a"], [2, "b"], [3, "c"]]).entries(), keys: () => new Map([[1, "a"], [2, "b"], [3, "c"]]).keys(), values: () => new Map([[1, "a"], [2, "b"], [3, "c"]]).values(),
  set: () => new Set([1, 2, 3]).values(), pairs: () => new Set([1, 2, 3]).entries(), list: () => [1, 2, 3].values(), index: () => [1, 2, 3].entries(), text: () => "abc"[Symbol.iterator](), typed: () => new Uint8Array([1, 2, 3]).values(),
};
const show = (f) => { try { return JSON.stringify(f()); } catch (e) { return e.name; } };
const sym = Symbol("s");
class Mark { constructor(o) { return o; } }
class Secret extends Mark { #x = 7; static of(o) { return #x in o ? o.#x : "none"; } }
for (const name in make) {
  const it = make[name](), out = [name], first = it.next().value;
  out.push(show(() => first));
  it.foo = 1; it[sym] = 2; it[5] = 3; Object.defineProperty(it, "far", { get() { return this === it; }, enumerable: false, configurable: true });
  out.push(show(() => [it.foo, it[sym], it[5], it.far, Object.keys(it), "foo" in it, "bar" in it, it.hasOwnProperty("far"), Object.getOwnPropertySymbols(it).length]));
  out.push(show(() => it.next().value));
  out.push(show(() => [delete it.foo, it.foo, Object.keys(it)]));
  out.push(show(() => { const o = Object.create(it); o.z = 1; return [o[5], o.far, show(() => o.next())]; }));
  new Secret(it); out.push(show(() => [Secret.of(it), Secret.of(make[name]())]));
  out.push(show(() => { const own = Object.getPrototypeOf(it), p = Object.create(own, { more: { value: 9 } }); Object.setPrototypeOf(it, p); return [it.more, Object.getPrototypeOf(it) === p, it[Symbol.toStringTag], it.next().value]; }));
  out.push(show(() => { Object.setPrototypeOf(it, null); return [typeof it.next, Object.getPrototypeOf(it)]; }));
  out.push(show(() => { for (const x of it) return x; return "end"; }));
  out.push(show(() => { Object.preventExtensions(it); it.other = 1; return [Object.isExtensible(it), "other" in it]; }));
  out.push(show(() => { "use strict"; it.other = 1; }));
  out.push(show(() => { Object.freeze(it); return [Object.isFrozen(it), Object.isFrozen(make[name]())]; }));
  console.log(out.join(" "));
}
// Freezing one before it has anything
for (const name in make) { const it = Object.freeze(make[name]()); let s = name; for (const x of it) s += " " + x; console.log(s, Object.isFrozen(it), Object.isSealed(it)); }
console.log(make.map().next.call(Object.assign(make.map(), { a: 1 })).value.join());
console.log("end");
