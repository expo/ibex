// A training run collects nothing. It has to get through all the same: with far more than 64 MB in all, and with JSON that is deeper than any stack of calls.
let kept = 0;
for (let i = 0; i < 40000; i++) { const a = new Array(400).fill(i); kept += a[i % 400] & 1; }
const deep = JSON.parse('['.repeat(3000) + '{"a":[1,"x"]}' + ']'.repeat(3000));
let x = deep, n = 0; while (Array.isArray(x)) { x = x[0]; n++; }
class Late { constructor(v) { this.v = v; } twice() { return this.v + this.v; } }
const late = [1, 'b', 2.5].map(v => new Late(v).twice());
console.log(kept, n, x.a.join(), late.join());
