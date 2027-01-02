const log = [];
const orig = Object.getOwnPropertyDescriptor(Uint8Array, Symbol.species);
const a = new Uint8Array([10, 20, 30, 40, 50, 60]);
const s = a.subarray(2);
Object.defineProperty(Uint8Array, Symbol.species, {
  configurable: true,
  value: function(buf, off, len) {
    log.push(off + ':' + len);
    return new Uint8Array(len);
  }
});
const res = s.subarray(1, { valueOf() { a.buffer.transfer(); return 3; } });
if (orig) Object.defineProperty(Uint8Array, Symbol.species, orig);
else delete Uint8Array[Symbol.species];
console.log(log.join(','), res.length);
