// y: begun_by (y/s/iter.lsr:772) calls known(x) without checking whether `f` is the built-in
// Symbol.iterator method. If a getter for Symbol.iterator restores the built-in property and
// returns a custom iterator function, list_with/each_with ignores `f` and iterates `x` directly.
const s = new Set([1, 2, 3]);
const orig = Set.prototype[Symbol.iterator];
Object.defineProperty(Set.prototype, Symbol.iterator, {
  get() {
    Object.defineProperty(Set.prototype, Symbol.iterator, {
      value: orig,
      writable: true,
      configurable: true,
    });
    return function () {
      let i = 0;
      return {
        next: () => (i < 2 ? { value: 77 + i++, done: false } : { done: true }),
      };
    };
  },
  configurable: true,
});
const res = Int32Array.from(s);
console.log(Array.from(res).join(","));
console.log("done");
