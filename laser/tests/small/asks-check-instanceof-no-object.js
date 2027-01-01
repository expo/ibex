// The same where x is no object.
"use strict";
function inst(x, c) { return x instanceof c; }
function F() {}
const p = new Proxy({}, {
  get(t, k, r) {
    if (k === Symbol.hasInstance) return () => true;
    return Reflect.get(t, k, r);
  }
});
console.log(inst(1, F));
Object.setPrototypeOf(F, p);
console.log(inst(1, F));
