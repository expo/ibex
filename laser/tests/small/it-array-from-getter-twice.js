// x (& was): Array.from reads v[Symbol.iterator] twice (once in ar_from, once in list_of/each).
const log = [];
const arr = [1, 2, 3];
Object.defineProperty(arr, Symbol.iterator, {
  get() {
    log.push("get-iter");
    return Array.prototype[Symbol.iterator];
  },
  configurable: true,
});
log.push("from:" + JSON.stringify(Array.from(arr)));
log.push("from-map:" + JSON.stringify(Array.from(arr, (x) => x * 2)));
console.log(log.join(","));
console.log("done");
