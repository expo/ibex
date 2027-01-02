const b = new ArrayBuffer(16);
const f = new Float32Array(b);
f.set([1, 2, 3, 4]);
f.constructor = { [Symbol.species]: function(n) { return new Int32Array(b, 4, n); } };
console.log(f.slice(0, 3).join(), new Int32Array(b).join());
