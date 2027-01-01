// `return` of an iterator that is a getter, on the prototype of a function that is used as a class.
let closed = 0;
function It(v) { this.v = v; this.i = 0; }
It.prototype.next = function () {
  return this.i++ < 3 ? { value: this.v + this.i, done: false } : { done: true };
};
Object.defineProperty(It.prototype, 'return', {
  get() { return function () { closed++; return { done: true }; }; },
  configurable: true,
});
class Iter {
  constructor(v) { this.v = v; }
  [Symbol.iterator]() { return new It(this.v); }
}
function run(v) {
  let r = 0;
  for (const x of new Iter(v)) {
    r = x;
    break;
  }
  return r;
}
let sum = 0;
for (let i = 0; i < 30; i++) sum += run(i);
console.log(sum, closed);
