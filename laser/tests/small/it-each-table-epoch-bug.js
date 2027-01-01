// x: each_table (x/s/iter.lsr:1185-1187) only checks W_IT_SETS/W_IT_MAPS when W_IT_EPOCH != W_EPOCH.
// If the callback adds SetIteratorPrototype.return and triggers s_it_check (updating W_IT_EPOCH)
// before throwing, each_table skips closing the iterator.
const log = [];
const s = new Set([1, 2, 3]);
const proto = Object.getPrototypeOf(s.values());
const err = new Error("boom");
try {
  Object.groupBy(s, (v) => {
    log.push("cb:" + v);
    proto.return = () => {
      log.push("set-return");
      return { done: true };
    };
    const tmp = [...[1]];
    if (tmp.length !== 1) log.push("bad");
    throw err;
  });
} catch (e) {
  log.push("caught:" + e.message);
} finally {
  delete proto.return;
}
console.log(log.join(","));
console.log("done");
