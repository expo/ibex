// Spread, Array.from, new Set and new Map read built-in sources from storage.
// Compare each with an iterator stepped by hand.
import assert from "node:assert/strict";

const step = iterable => {
  const iterator = iterable[Symbol.iterator](), out = [];
  for (let r = iterator.next(); !r.done; r = iterator.next()) out[out.length] = r.value;
  return out;
};
const object = {z: 1};
const values = [1, "a", object, null, undefined, true, 2.5, -0, NaN];
const holes = [1, , 3];
const long = Array.from({length: 3000}, (_, i) => "s" + i);
const map = new Map([[1, "a"], ["k", object], [2.5, 2.5]]);
const thinMap = new Map, thinSet = new Set;
for (let i = 0; i < 300; i++) { thinMap.set(i, i * 1.5); thinSet.add("q" + i); }
for (let i = 0; i < 300; i += 3) { thinMap.delete(i); thinSet.delete("q" + i); }
const owned = new Set([1, 2]);
owned[Symbol.iterator] = function* () { yield "own"; };
const getter = [1, 2, 3];
Object.defineProperty(getter, 1, {get: () => "got"});
class Over extends Map { *[Symbol.iterator]() { yield ["over", 1]; } }

const sources = [[], values, [1.5, 2.5], holes, long, map, new Map, thinMap, new Set(values), new Set, thinSet,
  owned, getter, new Over([[1, 2]]), "a😀b", new Float64Array([1, 2.5]), Object.freeze([1, 2])];
for (const source of sources) {
  const expected = step(source);
  // Hold several results at once, so that a collection moves each of them.
  const got = [[...source], [0, ...source, 9, ...source], Array.from(source), [...new Set(source)]];
  assert.deepEqual(got[0], expected);
  assert.deepEqual(got[1], [0].concat(expected, 9, expected));
  assert.deepEqual(got[2], expected);
  assert.deepEqual(got[3], step(expected.reduce((set, v) => set.add(v), new Set)));
}
for (const source of [map, thinMap, new Map, thinSet, long]) for (const name of ["keys", "values", "entries"]) {
  const all = step(source[name]());
  assert.deepEqual([...source[name]()], all);
  assert.deepEqual(Array.from(source[name]()), all);
  const partial = source[name]();
  partial.next();
  assert.deepEqual([...partial], all.slice(1));
  assert.deepEqual(partial.next(), {value: undefined, done: true});
  assert.deepEqual([...partial], []);
}

// A cursor follows deletions and a clear.
const changing = new Map([[1, 1], [2, 2], [3, 3]]), cursor = changing.values();
cursor.next();
changing.delete(1); changing.delete(2); changing.set(4, 4);
assert.deepEqual([...cursor], [3, 4]);
const cleared = changing.keys();
cleared.next(); changing.clear(); changing.set(9, 9);
assert.deepEqual([...cleared], [9]);

for (const source of [map, map.entries(), [...map], new Set([...map]), new Map([[0, [1, "a"]], [1, ["k", object]], [2, [2.5, 2.5]]]).values()])
  assert.deepEqual([...new Map(source)], step(map));
assert.deepEqual([...new Map([[1, 2], [1, 3], [-0, "z"], [0, "y"]])], [[1, 3], [0, "y"]]);
assert.deepEqual([...new Map([{0: "k", 1: "v"}, ["a"]])], [["k", "v"], ["a", undefined]]);
for (const bad of [[1], [[1, 2], 3], ["ab"], [null]]) assert.throws(() => new Map(bad), TypeError);

// A result does not share storage with its source.
const copy = [...long], numbers = [0.5], copied = [...numbers];
copy[0] = "changed"; copy.push("x"); copied[0]++;
assert.deepEqual([long[0], long.length, numbers[0]], ["s0", 3000, 0.5]);

if (process.argv[2] === "long") {
  // This used to stop at 1,000,000 without an error.
  const count = 1_000_005, big = new Map;
  for (let i = 0; i < count; i++) big.set(i, i);
  function* generate() { for (let i = 0; i < count; i++) yield i; }
  assert.equal([...big.values()].length, count);
  assert.equal([...generate()].length, count);
}
console.log("ok");
