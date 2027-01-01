const a = new Uint8Array([10, 20, 30, 40]);
const s = a.subarray(1);
a.extra = 1;
a.buffer.transfer();
console.log(a.length, s.length, s[0], s.buffer.detached);
