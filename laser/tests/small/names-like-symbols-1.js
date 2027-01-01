// A name of the program that looks like what the compiler calls a symbol, with a number that is none of its objects.
class Box {
  constructor(n) { this.n = n; }
}
const k = '@@' + 'sym:4294967295';
const b = new Box(5);
Object.defineProperty(b, k, { get() { return 42; }, configurable: true });
console.log(b[k]);
