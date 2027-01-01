// The line that an error names is the one where it was made, not that of `super()`, of a class, or where it was thrown again.
class Own extends Error {
  constructor(m) {
    super(m);
    this.code = 1;
  }
}
class Implicit extends Own {}
const line = (e) => +(/ line (\d+)$/.exec(e.stack) ?? /:(\d+):\d+\)?$/m.exec(e.stack))[1];
const makers = [
  () => new Own("a"),
  () =>
    new Implicit(
      "b"),
  () => new RangeError("c"),
  () => { try { null.x } catch (e) { return e } },
  () => {
    try {
      for (const x of [1]) {
        try { undefinedName(x) } finally {
          x + 1;
        }
      }
    } catch (e) {
      return e;
    }
  },
  () => new Own(new Own("inner").message),
];
console.log(makers.map((f) => line(f())).join());
const plain = new Error("in the main program");
console.log(line(plain), plain.message);
try {
  for (const x of [1]) throw plain;
} catch (e) { console.log(line(e), e === plain) }
