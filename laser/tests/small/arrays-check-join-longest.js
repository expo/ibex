// Heap 4000
"use strict";
const join = Array.prototype.join;
const half = "x".repeat(268435444);
try {
  const s = join.call([half, half, 1.5], "");
  console.log("ok:", s.length);
} catch (e) {
  console.log("err:", e.name);
}
