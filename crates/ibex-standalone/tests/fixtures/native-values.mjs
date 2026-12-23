// @ref LLP 0019.003#32-binary-data — values that take a native path keep the
// identity, prototypes and errors of the JavaScript they replaced.
import assert, { AssertionError } from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { AsyncLocalStorage } from 'node:async_hooks';
import { EventEmitter, once } from 'node:events';
import { isDeepStrictEqual } from 'node:util';
import { Worker } from 'node:worker_threads';

// Buffer views share storage, clamp ranges and keep their prototype.
const buf = Buffer.from('hello world');
const view = buf.subarray(-5, 100);
assert(Buffer.isBuffer(view) && view.buffer === buf.buffer && view.toString() === 'world');
view[0] = 87;
assert.equal(buf.toString(), 'hello World');
assert.equal(buf.subarray(8, 2).length, 0);
assert.equal(buf.copy(buf, 3, 0, 5), 5);
assert.equal(buf.toString(), 'helhellorld');
assert.equal(Buffer.alloc(3).write('a日'), 1);
assert.equal(Buffer.alloc(4).write('a日'), 4);
assert.equal(Buffer.from('\ud800').toString('hex'), 'efbfbd');
assert.equal(Buffer.from('abc').compare(Buffer.from('abd')), -1);
assert(!Buffer.from('abc').equals(Buffer.from('ab')));
assert.throws(() => Buffer.alloc(2).readUInt32LE(0), { code: 'ERR_BUFFER_OUT_OF_BOUNDS' });
assert.throws(() => Buffer.alloc(8).readUInt32LE(5), { code: 'ERR_OUT_OF_RANGE' });
assert.throws(() => Buffer.alloc(8).writeUInt8(256), { code: 'ERR_OUT_OF_RANGE' });
const wide = Buffer.alloc(8);
for (const [name, value] of [['BigUInt64LE', 2n ** 64n - 1n], ['BigInt64BE', -5n], ['DoubleBE', 1.5], ['Int32LE', -7]]) {
  wide['write' + name](value);
  assert.equal(wide['read' + name](), value);
}

// Comparison and cloning agree on dates, collections and bytes.
const value = () => ({ d: new Date(5), m: new Map([['k', [1, { x: NaN }]]]), s: new Set([1, 'a']), b: Buffer.from('q'), z: -0 });
assert.deepStrictEqual(value(), value());
for (const change of [v => v.d.setTime(6), v => v.m.set('k', 1), v => v.s.add(2), v => { v.b[0] = 1; }, v => { v.z = 0; }, v => { v.d.tag = 1; }]) {
  const other = value();
  change(other);
  assert(!isDeepStrictEqual(value(), other), String(change));
  assert.throws(() => assert.deepStrictEqual(value(), other), AssertionError);
}
assert(!isDeepStrictEqual({ a: undefined }, { b: undefined }));
assert(!isDeepStrictEqual([], {}));
const shared = { n: 1 };
const clone = structuredClone({ a: shared, b: shared, d: new Date(5), m: new Map([[shared, new Set([2])]]) });
assert(clone.a === clone.b && clone.a !== shared && clone.m.has(clone.a));
assert(clone.d instanceof Date && clone.d.getTime() === 5);
assert.throws(() => structuredClone({ f() {} }), { name: 'DataCloneError' });
let reads = 0;
assert.equal(structuredClone({ get g() { return ++reads; } }).g, 1);

// A digest holds its first input. It must own the bytes, not a view of them.
const input = Buffer.from('abc');
const digests = [crypto.createHash('sha256').update(input), crypto.createHmac('sha256', input).update(input)];
input.fill(0);
assert.equal(digests[0].copy().digest('hex'), crypto.hash('sha256', 'abc'));
assert.equal(digests[0].digest('hex'), 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad');
assert.equal(digests[1].digest('hex'), '2f02e24ae2e1fe880399f27600afa88364e6062bf9bbe114b32fa8f23d03608a');
assert.throws(() => digests[0].update('x'), { code: 'ERR_CRYPTO_HASH_FINALIZED' });
assert.deepEqual(Object.keys(crypto.createHash('md5')), ['_options']);
const streamed = crypto.createHash('sha256');
streamed.update('a');
const [out] = await new Promise(resolve => {
  const chunks = [];
  streamed.on('data', c => chunks.push(c)).on('end', () => resolve(chunks));
  streamed.write('b');
  streamed.end('c');
});
assert.equal(out.toString('hex'), crypto.hash('sha256', 'abc'));

// Known answers for the block modes: FIPS 197 C.1 and the GCM specification's case 2.
const zero = Buffer.alloc(16);
const block = crypto.createCipheriv('aes-128-cbc', Buffer.from('000102030405060708090a0b0c0d0e0f', 'hex'), zero).setAutoPadding(false);
assert.equal(block.update('00112233445566778899aabbccddeeff', 'hex', 'hex') + block.final('hex'), '69c4e0d86a7b0430d8cdb78070b4c55a');
const gcm = crypto.createCipheriv('aes-128-gcm', zero, Buffer.alloc(12));
assert.equal(gcm.update(zero, null, 'hex') + gcm.final('hex'), '0388dace60b6a392f328c2b971b2fe78');
assert.equal(gcm.getAuthTag().toString('hex'), 'ab6e47d42cec13bdf53a67b21257bddf');

// Stats carry both units, and their methods come from the prototype.
const file = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'ibex-values-')), 'f');
fs.writeFileSync(file, 'four');
const big = fs.statSync(file, { bigint: true }), plain = fs.statSync(file);
assert(big.size === 4n && plain.size === 4 && big.isFile() && plain.isFile() && !plain.isDirectory());
assert.equal(big.mtimeNs / 1000000n, big.mtimeMs);
assert.equal(Number(big.mtimeMs), Math.floor(plain.mtimeMs));
assert(plain instanceof fs.Stats && plain.mtime instanceof Date);

// The cached directory follows chdir.
const start = process.cwd();
process.chdir(path.dirname(file));
assert.equal(fs.realpathSync('.'), process.cwd());
assert.throws(() => process.chdir('missing'), { code: 'ENOENT' });
process.chdir(start);
assert.equal(process.cwd(), start);
fs.rmSync(path.dirname(file), { recursive: true });

// Consecutive ticks change context directly. Each still sees its own stores,
// including after a tick that enters another store or throws.
const als = new AsyncLocalStorage(), seen = [];
process.once('uncaughtException', e => seen.push(e.message + als.getStore()));
als.run('a', () => {
  process.nextTick(() => { seen.push(als.getStore()); als.enterWith('leak'); process.nextTick(() => seen.push(als.getStore())); });
  process.nextTick(() => { throw new Error('boom:'); });
  process.nextTick((x, y) => seen.push(als.getStore() + x + y), 1, 2);
});
process.nextTick(() => seen.push(als.getStore()));
await new Promise(setImmediate);
assert.deepEqual(seen, ['a', 'boom:a', 'a12', undefined, 'leak']);
assert.equal(als.getStore(), undefined);

// A call between modules throws, recurses, overflows and suspends as usual.
const emitter = new EventEmitter();
let depth = 0;
emitter.on('down', n => { depth++; if (n) emitter.emit('down', n - 1); });
emitter.emit('down', 100);
assert.equal(depth, 101);
emitter.on('throw', () => { throw new TypeError('mine'); });
for (let i = 0; i < 50; i++) assert.throws(() => emitter.emit('throw'), { name: 'TypeError', message: 'mine' });
// Without end it reaches the limit on nested entries. Unoptimized frames need the larger stack of a
// worker for that, and under stress, which takes the general entry, not even that is enough.
if (process.env.IBEX_GC_STRESS !== '1') {
  const worker = new Worker(`const emitter = new (require('node:events'))();
    emitter.on('forever', () => emitter.emit('forever'));
    require('node:assert').throws(() => emitter.emit('forever'), RangeError);`, { eval: true });
  assert.deepEqual(await once(worker, 'exit'), [0]);
}
emitter.emit('down', 1);
assert.equal(depth, 103);
const order = [];
emitter.on('later', async function (x) { order.push(this === emitter, x); await null; order.push('resumed'); });
emitter.emit('later', 7);
order.push('sync');
await null;
assert.deepEqual(order, [true, 7, 'sync', 'resumed']);
console.log('ok');
