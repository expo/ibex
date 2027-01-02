// `x instanceof F` was remembered, and F then gets a proxy as its prototype that gives a Symbol.hasInstance.
"use strict";
function inst(x, c) { return x instanceof c; }
function F() {}
Object.defineProperty(F, "prototype", { value: {}, writable: false, configurable: false });
const p = new Proxy({}, {
  get(t, k, r) {
    if (k === Symbol.hasInstance) return () => true;
    return Reflect.get(t, k, r);
  }
});
console.log(inst({}, F));
Object.setPrototypeOf(F, p);
console.log(inst({}, F));
