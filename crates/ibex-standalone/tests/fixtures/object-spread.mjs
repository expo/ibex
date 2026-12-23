// Spreading a large object must give what copying each own enumerable property gives.
import assert from "node:assert/strict";
const sym = Symbol("s"), big = () => Object.fromEntries(Array.from({length: 300}, (_, i) => ["k" + i, {i}]));
const copy = (source, target = {}) => {
  for (const key of Reflect.ownKeys(source)) {
    const own = Object.getOwnPropertyDescriptor(source, key);
    if (own?.enumerable) Object.defineProperty(target, key, {value: source[key], writable: true, enumerable: true, configurable: true});
  }
  return target;
};
const shapes = {
  plain: o => o,
  numbered: o => { for (const i of [9, 2, 40, 1]) o[i] = i; },
  deleted: o => { for (let i = 0; i < 300; i += 3) delete o["k" + i]; o.k0 = 1; o.late = 2; },
  symbols: o => { o[sym] = 1; o[7] = 7; o.z = 1; },
  hidden: o => { Object.defineProperty(o, "h", {value: 1}); Object.defineProperty(o, "r", {value: 1, enumerable: true}); },
  getter: o => { Object.defineProperty(o, "g", {get() { return this.k1; }, enumerable: true}); },
  proto: o => { Object.defineProperty(o, "__proto__", {value: 5, enumerable: true, writable: true, configurable: true}); },
  frozen: o => { Object.freeze(o); },
  nullProto: o => { Object.setPrototypeOf(o, null); },
  removed: o => { delete o.k299; delete o.k298; },
};
for (const [name, change] of Object.entries(shapes)) {
  const source = big(); change(source);
  for (const [got, want] of [
    [{...source}, copy(source)], [{a: 1, k5: 0, ...source}, copy(source, {a: 1, k5: 0})],
    [{...source, k7: 1, zz: 2}, Object.assign(copy(source), {k7: 1, zz: 2})], [{...source, ...source}, copy(source)],
  ]) {
    assert.deepEqual(Reflect.ownKeys(got), Reflect.ownKeys(want), name);
    for (const key of Reflect.ownKeys(want)) assert.deepEqual(Object.getOwnPropertyDescriptor(got, key), Object.getOwnPropertyDescriptor(want, key), name);
    assert.equal(Object.getPrototypeOf(got), Object.prototype);
    got.added = 1; assert(!("added" in source)); if (name !== "frozen") { source.k10 = 9; if (got.k10 !== 9) assert.equal(typeof got.k10, "object"); source.k10 = want.k10; }
  }
  const {k1, ...rest} = source; assert(!("k1" in rest)); assert.equal(rest.k2, source.k2);
}
console.log("ok");
