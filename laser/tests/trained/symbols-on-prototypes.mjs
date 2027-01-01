// Symbols on prototypes that nobody can write, or that are getters: a compiled program must not hand everything to the interpreter because of them (research session, Round 19).
class AbortCtrl {
  constructor(v) { this.v = v; }
  getVal() { return this.v; }
}
// Matches React Native AbortController2.prototype[Symbol.toStringTag] (non-writable symbol property!)
Object.defineProperty(AbortCtrl.prototype, Symbol.toStringTag, {
  configurable: true,
  enumerable: false,
  writable: false,
  value: "AbortCtrl"
});
// Also test accessor symbol property on another class prototype
class WithAccSym {
  constructor(n) { this.n = n; }
  inc() { return this.n + 1; }
}
Object.defineProperty(WithAccSym.prototype, Symbol.toStringTag, {
  configurable: true,
  get() { return "AccSym#" + this.n; }
});
let s = 0;
for (let i = 0; i < 200; i++) {
  let a = new AbortCtrl(i);
  let b = new WithAccSym(i);
  s += a.getVal() + b.inc();
}
let a0 = new AbortCtrl(7), b0 = new WithAccSym(9);
console.log(s, Object.prototype.toString.call(a0), Object.prototype.toString.call(b0), a0[Symbol.toStringTag], b0[Symbol.toStringTag]);
