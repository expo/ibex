class Holder { constructor() { this.id = null; } }
const arr = [10, 20, 30, 40, 50];
function readIdx(h, mode) { if (mode === 1) return arr[h.id]; return h.id + 100; }
const h = new Holder();
let s = 0;
for (let i = 0; i < 50; i++) { h.id = i % 5; s += readIdx(h, 1) + readIdx(h, 0); }
console.log(s);
