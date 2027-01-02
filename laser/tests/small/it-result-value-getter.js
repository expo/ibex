// The result object of next() is not held while its getter `value` runs.
const it = { __proto__: Iterator.prototype, i: 0, next() { const i = ++this.i; return { done: i > 2, get value() { return "v" + i; } }; } };
console.log([...it].join());
console.log("end");
