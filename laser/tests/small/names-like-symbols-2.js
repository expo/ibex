// The same with a number that is larger than any that the compiler counts with.
class Box {
  constructor(n) { this.n = n; }
}
const k = '@@' + 'sym:5000000000';
const b = new Box(5);
Object.defineProperty(b, k, { get() { return 42; }, configurable: true });
console.log(b[k]);
