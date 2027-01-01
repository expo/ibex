// The length of something like a list is a new object, whose conversion takes several calls.
const junk = []; const fill = () => { for (let i = 0; i < 9; i++) junk[i] = { i }; };
const o = { get length() { const n = { v: 2 }; return { get [Symbol.toPrimitive]() { fill(); return undefined; }, get valueOf() { fill(); const k = n; return () => k.v; } }; }, 0: "a", 1: "b" };
console.log([...Array.prototype.values.call(o)].join()); console.log("end");
