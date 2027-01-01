// The same with the number of an object that there is, as a getter, as a field and in a literal.
class Box {
  constructor(n) { this.n = n; }
}
const b = new Box(5);
Object.defineProperty(b, '@@sym:0', { get() { return 789; }, configurable: true });
const o = {};
Object.defineProperty(o, '@@sym:0', { get() { return 456; }, configurable: true });
const b2 = new Box(5);
b2['@@sym:0'] = 123;
const o2 = { '@@sym:0': 321 };
console.log(b['@@sym:0'], o['@@sym:0'], b2['@@sym:0'], o2['@@sym:0']);
