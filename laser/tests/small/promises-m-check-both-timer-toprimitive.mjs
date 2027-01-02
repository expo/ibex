// Test: timer object lacks [Symbol.toPrimitive] and cannot be cleared via clearTimeout(+t)
const t = setTimeout(() => console.log("not cleared"), 20);
console.log(typeof t[Symbol.toPrimitive]);
clearTimeout(+t);
setTimeout(() => console.log("done"), 40);
