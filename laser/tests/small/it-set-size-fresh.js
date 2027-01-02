// `size` is a new object whose conversion takes several calls.
const junk = []; const fill = () => { for (let i = 0; i < 9; i++) junk[i] = { i }; };
const o = { get size() { const n = { v: 2 }; return { get [Symbol.toPrimitive]() { fill(); return undefined; }, get valueOf() { fill(); const k = n; return () => k.v; } }; }, has: x => x == 1, keys: () => [1, 9].values() };
console.log([...new Set([1, 2]).union(o)].join()); console.log("end");
