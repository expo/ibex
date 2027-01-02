// The same as the name of a getter that an object puts on itself.
class Box {
  constructor(x) { this['\u{10fffe}'] = x; }
}
const b1 = new Box(10);
const b2 = new Box(20);
Object.defineProperty(b2, '\u{10fffe}', { get() { return 999; }, configurable: true });
function getIt(b) { return b['\u{10fffe}']; }
let r1, r2;
for (let i = 0; i < 30; i++) {
  r1 = getIt(b1);
  r2 = getIt(b2);
}
console.log(r1, r2);
