// An iterator gets its `return` later, and a loop that is left early runs it.
class It {
  constructor(v) { this.v = v; this.i = 0; }
  next() { return this.i++ < 3 ? { value: this.v + this.i, done: false } : { done: true }; }
  [Symbol.iterator]() { return this; }
}
let closed = 0;
It.prototype.return = function () { closed++; return { done: true }; };
function run(v) {
  let r = 0;
  for (const x of new It(v)) {
    r = x;
    break;
  }
  return r;
}
let sum = 0;
for (let i = 0; i < 30; i++) sum += run(i);
console.log(sum, closed);
