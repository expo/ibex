// `x instanceof f` goes up the prototypes and compares each with one that only a getter gave. If nobody holds that one, its place is free, and a new object that comes to lie there is taken for it.
const f = () => { }; let asks = 0; Object.defineProperty(f, 'prototype', { get() { asks++; return Object.create(null); } });
const chain = (n) => { let o = Object.create(null); for (let i = 1; i < n; i++) o = Object.create(o); return o; };
const large = () => { let junk = null; for (let i = 0; i < 1500; i++) junk = [new Array(1000).fill(i), junk && junk[0]]; return chain(3000); };       // enough for a collection
const x = new Proxy({}, { getPrototypeOf: () => asks % 4 === 3 ? large() : chain(40) }); let wrong = 0;
for (let i = 0; i < 24; i++) if (x instanceof f) wrong++;
class C { static get [Symbol.hasInstance]() { return undefined; } } console.log(asks, wrong, x instanceof Object, chain(3) instanceof C);
