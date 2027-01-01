const b = new ArrayBuffer(8);
const a = new Int8Array(b);
a.set([1, 2, 3, 4, 5, 6, 7, 8]);
a.constructor = { [Symbol.species]: function(n) { return new Uint8Array(b, 1, n); } };
console.log(a.slice(0, 4).join(), a.join());
