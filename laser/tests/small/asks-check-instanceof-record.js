// The prototype of F is a record that takes another form once something inherits from it.
"use strict";
function inst(x, c) { return x instanceof c; }
function makeP() { return { a: 1, b: 2 }; }
const P = makeP();
function F() {}
Object.defineProperty(F, "prototype", { value: P, writable: false, configurable: false });

const dummy = {};
inst(dummy, Object);
console.log("before:", inst({}, F));
const child = Object.create(P);
console.log("after:", inst(child, F));
