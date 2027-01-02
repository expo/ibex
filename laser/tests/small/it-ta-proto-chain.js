// y/s/iter.lsr:373,413 (`check`, `known`):
// `check` checks own @@iterator on each TypedArray prototype (I_TA0..11), but never checks that
// their prototype is still %TypedArray%.prototype, so Object.setPrototypeOf(Int8Array.prototype, ...) is ignored.
const custom = {
  [Symbol.iterator]() {
    let i = 0;
    return { next() { return i < 2 ? { value: 100 + i++, done: false } : { done: true }; } };
  }
};
const origProto = Object.getPrototypeOf(Int8Array.prototype);
Object.setPrototypeOf(Int8Array.prototype, custom);
const ta = new Int8Array([1, 2, 3]);
console.log("spread:", [...ta].join(","));
const out = [];
for (const v of ta) out.push(v);
console.log("for-of:", out.join(","));
Object.setPrototypeOf(Int8Array.prototype, origProto);
console.log("done");
