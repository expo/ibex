class Base {
  #secret = 42;
  constructor(o) {
    this.a = 1;
    if (o) return o;
  }
  static hasSecret(x) { return #secret in x; }
}
class Sub extends Base {
  constructor(o) {
    super(o);
    this.b = 2;
  }
}
function copyTwo(x) { return { ...x, z: 9 }; }
for (let i = 0; i < 20; i++) {
  new Base();
  new Sub();
  copyTwo({ a: i, b: i });
}
const s0 = new Sub(new Base());
const c2 = copyTwo(s0);
console.log(Base.hasSecret(s0), Base.hasSecret(c2), Object.keys(c2).join(','));
