// The program may give up on compiled code here: a function that is used as a class gets another prototype when there are objects already. That had no effect once.
const late = 1;
function F(a) { this.a = a; } F.prototype.get = function () { return this.a; };
function G(a) { this.a = a; this.b = 1; } G.prototype.get = function () { return this.a + this.b; };
let sum = 0; for (let i = 0; i < 5000; i++) { sum += new F(i).get() + new G(i).get(); }
console.log(sum);
if (late) {
  const was = F.prototype, f = new F(1);
  F.prototype = { get() { return 'new ' + this.a; }, more: 2 };
  console.log(new F(3).get(), new F(3).more, f.get(), f instanceof F, new F(1) instanceof F, Object.getPrototypeOf(f) === was, F.prototype.more, F.a);
  F.extra = 5; G.prototype = F.prototype; console.log(new G(4).get(), new G(4).b, F.extra, Object.keys(F).join(), G.name, F.prototype === G.prototype);
}
