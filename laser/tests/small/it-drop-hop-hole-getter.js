// y: hop (y/s/iter.lsr:1376) checks `m.kinds[kind_at(m, r)].flat != 0`, which is true for G_ARR
// (KT[G_ARR].flat == 9), so the hole-checking loop never runs and `arr.values().drop(n)` skips
// getters on Array.prototype for holes.
let log = "";
Object.defineProperty(Array.prototype, 0, {
  get() {
    log += "getter-0;";
    return 999;
  },
  configurable: true,
});
try {
  const a = new Array(3);
  a[2] = 42;
  const r = a.values().drop(2).toArray();
  log += "res:" + r.length + ":" + r[0];
} finally {
  delete Array.prototype[0];
}
console.log(log);
console.log("done");
