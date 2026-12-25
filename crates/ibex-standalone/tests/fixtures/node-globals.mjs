// @ref LLP 0019.003#3-built-in-identity-and-discovery — a Node global read
// without its getter must follow every way of changing the property.
import assert from 'node:assert';

const p0 = process, b0 = Buffer, perf = performance;
const read = () => [process, Buffer, performance];
const settle = (at, value) => { for (let i = 0; i < 5; i++) assert(Object.is(read()[at], value)); };
settle(0, p0);
settle(1, b0);
const d = Object.getOwnPropertyDescriptor(globalThis, 'process');
assert.deepEqual([d.get.name, d.get.length, d.set.length, d.enumerable, d.configurable], ['get', 0, 1, false, true]);
assert.equal(d.get.call(null), p0);
process = 5;
settle(0, 5);
assert(globalThis.process === 5 && d.get() === 5);
globalThis.process = undefined;
settle(0, undefined);
process = p0;
settle(0, p0);
Object.defineProperty(globalThis, 'Buffer', { value: 7, writable: true, configurable: true });
settle(1, 7);
Buffer = 8;
settle(1, 8);
Object.defineProperty(globalThis, 'Buffer', { get() { return 9; }, configurable: true });
settle(1, 9);
delete globalThis.Buffer;
assert.equal(typeof Buffer, 'undefined');
assert.throws(read, ReferenceError);
globalThis.Buffer = b0;
settle(1, b0);
for (let i = 0; i < 2000; i++) {
  performance = { i };
  if (i % 50 === 0) new Array(1000).fill({});
  assert.equal(performance.i, i);
}
performance = perf;
settle(2, perf);
console.log('ok');

// `for...in` on a web object lists its methods, but not `constructor`.
for (const name of ['DOMException', 'TextDecoder', 'TextEncoder', 'URL', 'URLSearchParams']) {
  const C = globalThis[name], enumerable = Object.prototype.propertyIsEnumerable;
  assert.deepStrictEqual([enumerable.call(C, 'prototype'), enumerable.call(C.prototype, 'constructor'),
    enumerable.call(C.prototype, Symbol.toStringTag)], [false, false, false], name);
}
