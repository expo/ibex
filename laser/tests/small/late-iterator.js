// [Symbol.iterator] of a class is replaced later, by a name that the program gave the symbol.
class Base {
  constructor(v) { this.v = v; }
  [Symbol.iterator]() {
    let done = false;
    const v = this.v;
    return { next() { if (done) return { done: true }; done = true; return { value: v, done: false }; } };
  }
}
const sym = Symbol.iterator;
Base.prototype[sym] = function () {
  let done = false;
  const v = this.v + 1000;
  return { next() { if (done) return { done: true }; done = true; return { value: v, done: false }; } };
};
function go(x) {
  let s = 0;
  for (const v of x) s += v;
  return s;
}
let tot = 0;
for (let i = 0; i < 30; i++) tot += go(new Base(i));
console.log(tot);
