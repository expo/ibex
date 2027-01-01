// The same through Reflect and property descriptions.
const d = {}; for (let i = 0; i < 40; i++) d["k" + i] = i; const s = Symbol("s"); console.log(d.k3); console.log(Object.getOwnPropertyDescriptor(d, s), Reflect.has(d, s), Reflect.deleteProperty(d, s), Reflect.set(d, s, 1), d[s], d);
