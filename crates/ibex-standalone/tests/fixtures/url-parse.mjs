// The legacy URL parser searches for characters. Its answers are Node's, for clean and dirty input.
// @ref LLP 0019.003#3-built-in-identity-and-discovery — digests recorded from Node 26.7
import assert from 'node:assert';
import { createHash } from 'node:crypto';
import url from 'node:url';

const bits = ['http:', 'HTTP:', 'https:', 'file:', 'javascript:', 'mailto:', 'x-y:', '/', '//', '//', '/', 'a', 'Host.com', 'b%20c', '@', ':', ':80', ':8x', '?', '?q=1&r=2', '#', '#h',
  '\\', ' ', '\t', '\n', '"', "'", '<', '>', '`', '{', '|', '}', '^', ';', '%', '[::1]', '[', ']', '\u00e9', '\u00a0', '\ufeff', '*', '..', '.', '~', '\x7f', 'user:pw'];
let seed = 11;
const next = n => (seed = (Math.imul(seed, 48271) >>> 0) % 2147483647) % n;
const show = f => { try { return JSON.stringify(f()); } catch (e) { return e.name + ':' + e.code; } };
process.removeAllListeners('warning');
for (const [from, expected] of [[bits.filter(b => /^[!-[\]-~]*$/.test(b)), '622a8dfd1b8d8cf8'], [bits, '2de0ab5c4626c312']]) {
  const hash = createHash('sha256');
  for (let i = 0; i < 400; i++) {
    let s = i % 3 ? 'http://' : '';
    for (let k = 1 + next(8); k > 0; k--) s += from[next(from.length)];
    hash.update(show(() => url.parse(s)) + show(() => url.parse(s, true, true)) + show(() => url.resolve('http://q/w/e?r', s)));
  }
  assert.strictEqual(hash.digest('hex').slice(0, 16), expected);
}

// Headers: repeated names, order after set, and names the cache has seen.
const h = new Headers([['a', '1'], ['B', '2'], ['A', '3'], ['c', '4'], ['a', '5']]);
assert.strictEqual(h.get('a'), '1, 3, 5');
h.set('A', 'x');
assert.deepStrictEqual([...h], [['a', 'x'], ['b', '2'], ['c', '4']]);
h.set('d', ' y ');
assert.deepStrictEqual([h.get('D'), h.has('d'), h.has('e'), h.get('e')], ['y', true, false, null]);
for (const bad of ['', 'b c', '\u00e9']) for (let i = 0; i < 2; i++) assert.throws(() => h.get(bad), TypeError);
assert.throws(() => h.set('a', 'x\ny'), TypeError);
assert.strictEqual(h.get('a'), 'x');
for (let i = 0; i < 300; i++) h.set('N' + i, i);
assert.deepStrictEqual([h.get('n0'), h.get('n299'), h.get('N' + 200)], ['0', '299', '200']);

// subarray: only a plain Buffer is answered directly.
const b = Buffer.from('hello world');
class Bytes extends Uint8Array {}
Bytes.prototype.subarray = Buffer.prototype.subarray;
assert.deepStrictEqual([b.subarray(-5).toString(), b.subarray(2, 1).length, b.subarray('1', 3).toString(), b.subarray(NaN, 1.9).toString()], ['world', 0, 'el', 'h']);
for (const other of [new Bytes([1, 2, 3]), new Uint8Array([1, 2, 3])]) {
  const part = Buffer.prototype.subarray.call(other, 1);
  assert.deepStrictEqual([Buffer.isBuffer(part), [...part]], [true, [2, 3]]);
}
b.subarray(0, 1)[0] = 72;
assert.strictEqual(b.toString(), 'Hello world');
assert.deepStrictEqual(Reflect.ownKeys(Buffer.prototype).filter(k => String(k).includes('@')), []);
const big = Array.from({ length: 200 }, (_, i) => b.subarray(i % 11));
assert(big.every((p, i) => Object.getPrototypeOf(p) === Buffer.prototype && p.length === 11 - i % 11));
console.log('ok');
