// y (& was): check (y/s/iter.lsr:371) checks that I_TA0..I_TA11 have no own Symbol.iterator,
// but does not verify that their prototype is still I_TYPED. Changing Int32Array.prototype's
// prototype is ignored by the TypedArray fast path.
const log = [];
const origProto = Object.getPrototypeOf(Int32Array.prototype);
try {
  Object.setPrototypeOf(Int32Array.prototype, {
    [Symbol.iterator]() {
      log.push("custom-ta-iter");
      let i = 0;
      return {
        next: () => (i < 2 ? { value: 900 + i++, done: false } : { done: true }),
      };
    },
  });
  const ta = new Int32Array([1, 2, 3]);
  log.push("spread:" + JSON.stringify([...ta]));
  const out = [];
  for (const x of ta) out.push(x);
  log.push("forof:" + JSON.stringify(out));
} finally {
  Object.setPrototypeOf(Int32Array.prototype, origProto);
}
console.log(log.join(","));
console.log("done");
