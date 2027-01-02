// The own properties of functions.
function f1(x = 42) {}
const names = (o) => Object.getOwnPropertyNames(o).join(); console.log(names(f1));
function f2() {} console.log(Object.keys(f2).length, Reflect.ownKeys(f2)); for (const k in f1) console.log(k);
