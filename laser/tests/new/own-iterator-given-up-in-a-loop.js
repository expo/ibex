class C { i = 0; [Symbol.iterator]() { return this } next() { return { value: this.i++, done: this.i > 5 } } }
let s = 0; for (const x of new C) { if (x == 2) Object.prototype[0] = 1; s += x } console.log(s)
