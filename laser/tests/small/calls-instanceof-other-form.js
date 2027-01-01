// The prototype that `instanceof` looks for gets another form in between, by a trap.
const proto = { a: 1 };
function F() {}
F.prototype = proto;
const px = new Proxy({}, {
  getPrototypeOf() {
    Object.defineProperty(proto, 'd', { get() { return 4; } });
    return proto;
  }
});
console.log(px instanceof F);
