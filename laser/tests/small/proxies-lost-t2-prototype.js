// What `instanceof` looks for is an object that only the engine has. It goes, and what the trap makes lies at the same place
const C = new Proxy(function () {}, { get(o, k) { return k === "prototype" ? { a: 1 } : o[k]; } });
const p = new Proxy({}, { getPrototypeOf() { return { a: 1 }; } });
let yes = 0; for (let i = 0; i < 30; i++) if (p instanceof C) yes++; console.log(yes);
yes = 0; for (let i = 0; i < 30; i++) if (Function.prototype[Symbol.hasInstance].call(C, p)) yes++; console.log(yes);
