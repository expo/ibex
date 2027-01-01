// y: go (y/s/iter.lsr:522) sets `s.pad = W.it_last` whenever `why == 3 && x == W.it_gave`.
// If a custom iterator result's `done` getter runs another generator's `yield*` that yields the
// same result object, `outer.pad` is hijacked to that unrelated generator's ItRec (wrong values
// and use-after-free crash under GC=2).
const log = [];
let triggered = false;
const sharedResult = {
  value: "from-iter1",
  get done() {
    if (!triggered) {
      triggered = true;
      const g2 = (function* () {
        const genB = (function* () {
          yield* { [Symbol.iterator]: () => ({ next: () => sharedResult }) };
          yield "FROM-GENB-HIJACKED";
        })();
        yield* genB;
      })();
      g2.next();
    }
    return false;
  },
};
let count = 0;
const iter1 = {
  [Symbol.iterator]() {
    return {
      next() {
        count++;
        if (count === 1) return sharedResult;
        if (count === 2) return { value: "iter1-second", done: false };
        return { value: "iter1-done", done: true };
      },
    };
  },
};
function* outer() {
  const r = yield* iter1;
  log.push("ret:" + r);
}
const g = outer();
log.push(JSON.stringify(g.next()));
log.push(JSON.stringify(g.next()));
log.push(JSON.stringify(g.next()));
console.log(log.join("\n"));
console.log("done");
