// getPrototypeOf trap found by a getter, on a proxy that nobody else has
let n = 0, junk = [];
function fresh(k) {
  return new Proxy({ k }, { get getPrototypeOf() { for (let i = 0; i < 50; i++) junk[i] = { i, a: [i] }; return t => { n += t.k; return k ? fresh(k - 1) : null; }; } });
}
const w = Iterator.from({ next() { return { done: true }; }, __proto__: null, get [Symbol.iterator]() { return undefined; } });
const base = { next() { return { done: false, value: 7 }; } };
const p = new Proxy(base, { getPrototypeOf() { return fresh(5); } });
const r = Iterator.from(p);
console.log(n, r === p, r.next().value); console.log("end");
