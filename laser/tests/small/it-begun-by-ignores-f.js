// y/s/iter.lsr:759 (`begun_by`):
// `begun_by` calls `known(x)` without verifying that the already-read method `f` equals the built-in @@iterator.
const arr = [1, 2, 3];
Object.defineProperty(arr, Symbol.iterator, {
  configurable: true,
  get() {
    delete arr[Symbol.iterator];
    return function* () { yield 99; yield 100; };
  }
});
console.log("Array.from:", Array.from(arr).join(","));
console.log("done");
