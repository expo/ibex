// `next` of a class is replaced before the first loop: compiled code must not run the one that stands in the class.
class It {
  constructor(v) { this.v = v; this.i = 0; }
  next() { return this.i++ < 1 ? { value: this.v, done: false } : { done: true }; }
  [Symbol.iterator]() { return this; }
}
It.prototype.next = function () { return this.i++ < 1 ? { value: this.v + 1000, done: false } : { done: true }; };
function run(v) {
  let s = 0;
  for (const x of new It(v)) s += x;
  return s;
}
let tot = 0;
for (let i = 0; i < 30; i++) tot += run(i);
console.log(tot);
