'use strict';
const seen = [];
Object.defineProperty(Number.prototype, 'length', {
  configurable: true,
  get() { seen.push('len:' + typeof this); return 2; }
});
Object.defineProperty(Number.prototype, '0', {
  configurable: true,
  get() { seen.push('0:' + typeof this); return 10; }
});
Object.defineProperty(Number.prototype, '1', {
  configurable: true,
  get() { seen.push('1:' + typeof this); return 20; }
});
const a = Uint8Array.from(5);
delete Number.prototype.length;
delete Number.prototype[0];
delete Number.prototype[1];
console.log(a.join(','), seen.join(','));
