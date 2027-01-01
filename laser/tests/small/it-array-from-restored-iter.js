// y/s/iter.lsr:759 (`begun_by`):
// Same bug via Array.from with a custom constructor that restores Array.prototype[Symbol.iterator]
// after GetMethod already read the custom iterator method.
const orig = Array.prototype[Symbol.iterator];
Array.prototype[Symbol.iterator] = function* () { yield 42; };
class MyArr extends Array {
  constructor() {
    super();
    Array.prototype[Symbol.iterator] = orig;
  }
}
const r = Array.from.call(MyArr, [1, 2, 3]);
Array.prototype[Symbol.iterator] = orig;
console.log("CustomCtor restore:", r.join(","));
console.log("done");
