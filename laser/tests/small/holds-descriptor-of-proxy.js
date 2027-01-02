// proxy.c, proxy_own: the value in the descriptor comes from a getter, and nobody holds it while the target, itself a proxy, is asked whether it is extensible.
const junk = () => { const a = []; for (let i = 0; i < 60; i++) a.push({ a: "x" + i, b: [i, "y" + i] }); return a.length; };
const target = () => new Proxy({}, { isExtensible(t) { junk(); return true; }, getOwnPropertyDescriptor() { return undefined; } });
const p = () => new Proxy(target(), { getOwnPropertyDescriptor(t, k) { return { get value() { return { made: "just now, for " + k }; }, writable: true, enumerable: true, configurable: true }; } });
console.log(Object.getOwnPropertyDescriptor(p(), "x" + 1).value.made);
