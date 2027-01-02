
class Base {
  #secret = 42;
  constructor(o) {
    this.a = 1;
    if (o) return o;
  }
  static hasSecret(x) { return #secret in x; }
  static getSecret(x) { return x.#secret; }
}
class Sub extends Base {
  constructor(o) {
    super(o);
    this.b = 2;
  }
}

function copyOne(x) { return { ...x }; }
function copyTwo(x) { return { ...x, z: 9 }; }

for (let i = 0; i < 20; i++) {
  const b = new Base();
  const s = new Sub();
  copyOne({ a: i, b: i });
  copyTwo({ a: i, b: i });
}

const b0 = new Base();
const s0 = new Sub(b0);
const c1 = copyOne(s0);
const c2 = copyTwo(s0);
console.log(
  's0:', Base.hasSecret(s0), Base.getSecret(s0),
  'c1:', Base.hasSecret(c1),
  'c2:', Base.hasSecret(c2),
  'keys:', Object.keys(c1).join(','), Object.keys(c2).join(',')
);
