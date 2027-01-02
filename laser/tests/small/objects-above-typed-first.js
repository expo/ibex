"use strict";
// Compiled: a number as text, written to an object that inherits from a typed array and that nobody has read from before.
const t = new Uint8Array(3);
for (const k of ["-0", "-1", "1.5", 5, -1, 1.5, "7", "NaN", "Infinity", "x"]) {
  const o = Object.create(t); let r;
  try { o[k] = 9; r = "ok"; } catch (e) { r = e.name; }
  const p = Object.create(t); let s; try { s = Reflect.set(p, k, 9); } catch (e) { s = e.name; }
  console.log(String(k), typeof k, r, JSON.stringify(Object.getOwnPropertyDescriptor(o, k)), s, JSON.stringify(Object.getOwnPropertyDescriptor(p, k)));
}
