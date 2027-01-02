// Test object operations under tiny fuel portions (FUEL=...) to ensure fuel exhaustion
// terminates cleanly and never confuses "out of fuel" (X.unwind == 2) with "property not found"
// or "operation failed" (false).
"use strict";

function runWorkload() {
  const objs = [];
  for (let i = 0; i < 40; i++) {
    const o = { a: i, b: i * 2 };
    if (i % 3 === 0) Object.defineProperty(o, "ro", { value: i, writable: false, configurable: false });
    if (i % 4 === 0) Object.defineProperty(o, "g", { get() { return this.a + 1; }, set(v) { this.a = v; } });
    objs.push(o);
  }
  const arr = [1, 2, 3, 4, 5];
  arr[20] = 99;
  Object.defineProperty(arr, 3, { value: 33, configurable: false });
  const ta = new Int32Array([10, 20, 30, 40]);

  let sum = 0;
  for (let r = 0; r < 50; r++) {
    for (let i = 0; i < objs.length; i++) {
      const o = objs[i];
      sum += (o.g || o.a) + (o.ro || 0);
      o["k" + (r % 12)] = r;
      if ("b" in o) sum += o.b;
      sum += Object.keys(o).length;
    }
    arr.push(r);
    sum += arr[r % arr.length] || 0;
    ta[r % 4] = r;
    sum += ta[r % 4];
  }
  const f = { x: 1, y: 2, z: 3 };
  Object.freeze(f);
  console.log("fuel-ok", sum, Object.isFrozen(f), Object.isSealed(f), arr.length);
}
runWorkload();
