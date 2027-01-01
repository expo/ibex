// y/s/iter.lsr:1391-1402 (`hop`):
// For plain arrays G_ARR, m.kinds[G_ARR].flat is non-zero (1 + M_V), so `hop` treats them as
// hole-free and skips holes without invoking prototype getters.
const log = [];
Object.defineProperty(Array.prototype, 1, {
  configurable: true,
  get() { log.push("getter1"); return 99; }
});
const a = [10, , 30, 40];
const res = a.values().drop(2).toArray();
delete Array.prototype[1];
console.log(res.join(","), "|", log.join(","));
console.log("done");
