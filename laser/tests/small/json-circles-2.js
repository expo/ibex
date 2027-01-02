// Descriptions must never fetch constructor.prototype, call accessors, or
// ask a proxy or its target to describe itself.
let hits = 0;
function report(x) { x.self=x; try { JSON.stringify(x); } catch(e) { console.log(e.name, hits, e.message); } }
const trap = () => { hits++; throw new Error("trap"); };
const ctor = new Proxy(function Fake(){}, {get:trap, getOwnPropertyDescriptor:trap, getPrototypeOf:trap});
report({constructor:ctor});
report(Object.create({constructor:ctor}));
report(Object.create({get constructor(){return trap()}}));
report(new Proxy({}, {getPrototypeOf:trap}));
const head = new Proxy({}, {getPrototypeOf:trap, getOwnPropertyDescriptor:trap});
report(Object.create(head));
class Tree {}
const a = new Tree(); Object.defineProperty(a,"constructor",{get:trap}); report(a);
const o={"":{}};o[""][""]=o;try {JSON.stringify(o)}catch(e){console.log(e.message)}
console.log(hits);
