// Each callback is a new function, so a collection between steps can move it.
import assert from "node:assert/strict";
const numbers = Array.from({length: 1000}, (_, i) => i);
const forms = {
  map: () => numbers.values().map(x => x + 1).toArray(),
  filter: () => numbers.values().filter(x => x & 1).toArray(),
  flatMap: () => numbers.values().flatMap(x => [x, {x}.x]).toArray(),
  chain: () => numbers.values().map(x => ({x})).filter(o => o.x % 3).drop(5).take(400).map(o => o.x).toArray(),
  reduce: () => numbers.values().map(x => x + 1).reduce((a, b) => a + b),
  generator: () => (function* () { for (const x of numbers) yield {x}; })().map(o => o.x * 2).toArray(),
};
for (const [name, run] of Object.entries(forms)) {
  const expected = run();
  for (let i = 0; i < 200; i++) assert.deepEqual(run(), expected, name);
}
console.log("ok");
