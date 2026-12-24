// Byte searches, fills, copies, joins and digests that the host answers directly agree with a plain reference.
// @ref LLP 0019.003#32-binary-data — anything unusual still runs the JavaScript version
import assert from 'node:assert';
import crypto from 'node:crypto';
import util from 'node:util';
import zlib from 'node:zlib';

const outcome = f => { try { return f(); } catch (e) { return e.name + ':' + e.code; } };
let seed = 11;
const next = n => (seed = (Math.imul(seed, 48271) >>> 0) % 2147483647) % n;
const make = n => Buffer.from(Array.from({ length: n }, () => 97 + next(3)));

const search = (b, needle, from) => {
  for (let i = from; i + needle.length <= b.length; i++) if (needle.every((x, k) => b[i + k] === x)) return i;
  return -1;
};
for (let i = 0; i < 300; i++) {
  const b = make(1 + next(60)), needle = make(1 + next(4)), from = next(b.length), text = needle.toString();
  const expected = search(b, [...needle], from);
  for (const v of [needle, new Uint8Array(needle), text]) {
    assert.strictEqual(b.indexOf(v, from), expected);
    assert.strictEqual(b.includes(v, from), expected !== -1);
    assert.strictEqual(b.indexOf(v), search(b, [...needle], 0));
  }
  assert.strictEqual(b.indexOf(needle[0] + 256, from), search(b, [needle[0]], from));
}
const abc = Buffer.from('abcabc');
assert.deepStrictEqual([abc.indexOf(''), abc.indexOf('', 4), abc.indexOf('', 99), abc.indexOf('c', -1), abc.indexOf('a', 99), abc.indexOf(98.9),
  abc.indexOf(-159), abc.indexOf('é'), abc.indexOf('6263', 'hex'), abc.indexOf('b', undefined), Buffer.alloc(0).indexOf('a'),
  abc.indexOf(abc), abc.indexOf('abcabcabc')], [0, 4, 6, 5, -1, 1, 0, -1, 1, 1, -1, 0, -1]);
for (const bad of [undefined, null, {}, [], Symbol('s'), true]) assert.strictEqual(outcome(() => abc.indexOf(bad)), 'TypeError:ERR_INVALID_ARG_TYPE');

const fill = (...a) => [...Buffer.alloc(4, 9).fill(...a)];
assert.deepStrictEqual([fill(3), fill(259), fill(-1), fill(1.7), fill('a'), fill(''), fill('ab'), fill('é'), fill(true), fill(7, 1), fill(7, 1, 2), fill('61', 'hex')],
  [[3, 3, 3, 3], [3, 3, 3, 3], [255, 255, 255, 255], [1, 1, 1, 1], [97, 97, 97, 97], [0, 0, 0, 0], [97, 98, 97, 98], [195, 169, 195, 169], [1, 1, 1, 1], [9, 7, 7, 7], [9, 7, 9, 9], [97, 97, 97, 97]]);
const filled = Buffer.alloc(3);
assert.strictEqual(filled.fill(1), filled);
assert.strictEqual(filled.subarray(1, 2).fill(5).length, 1);
assert.deepStrictEqual([...filled], [1, 5, 1]);

const to = Buffer.alloc(6, 0);
assert.strictEqual(abc.copy(to), 6);
assert.strictEqual(abc.copy(to, 4), 2);
assert.strictEqual(abc.copy(to, 0, 1, 3), 2);
assert.strictEqual(abc.copy(to, 1, undefined, 2), 2);
assert.strictEqual(to.toString(), 'babaab');
assert.strictEqual(abc.copy(to, 9), 0);
assert.strictEqual(to.copy(to, 1, 0, 4), 4);
assert.strictEqual(to.toString(), 'bbabab');
assert.strictEqual(abc.copy(new Uint16Array(2)), 4);
assert.deepStrictEqual([() => abc.copy(), () => abc.copy({}), () => abc.copy(to, -1), () => abc.copy(to, 0, 9)].map(outcome),
  ['TypeError:ERR_INVALID_ARG_TYPE', 'TypeError:ERR_INVALID_ARG_TYPE', 'RangeError:ERR_OUT_OF_RANGE', 'RangeError:ERR_OUT_OF_RANGE']);

for (let i = 0; i < 200; i++) {
  const list = Array.from({ length: next(6) }, () => next(3) ? make(next(40)) : new Uint8Array(make(next(40))));
  const all = list.flatMap(b => [...b]);
  assert.deepStrictEqual([...Buffer.concat(list)], all);
  const n = next(120);
  assert.deepStrictEqual([...Buffer.concat(list, n)], Array.from({ length: list.length ? n : 0 }, (_, k) => all[k] ?? 0));
}
assert.ok(Buffer.isBuffer(Buffer.concat([new Uint8Array(1)])));
const big = Buffer.concat([Buffer.alloc(70000, 1), Buffer.alloc(70000, 2)]);
assert.deepStrictEqual([big.length, big[69999], big[70000], big[139999]], [140000, 1, 2, 2]);
let reads = 0;
const lazy = [abc, abc];
Object.defineProperty(lazy, 1, { get() { reads++; return abc; } });
assert.strictEqual(Buffer.concat(lazy).toString(), 'abcabcabcabc');
assert.ok(reads > 0);
const odd = Buffer.from('xyz');
Object.defineProperty(odd, 'length', { value: 1 });
assert.strictEqual(Buffer.concat([odd, abc]).toString(), 'xyzabcabc');
assert.deepStrictEqual([() => Buffer.concat(abc), () => Buffer.concat([abc, 'x']), () => Buffer.concat([abc, , abc]), () => Buffer.concat([abc], -1)].map(outcome),
  ['TypeError:ERR_INVALID_ARG_TYPE', 'TypeError:ERR_INVALID_ARG_TYPE', 'TypeError:ERR_INVALID_ARG_TYPE', 'RangeError:ERR_OUT_OF_RANGE']);
assert.strictEqual(Buffer.concat(new Proxy([abc, abc], {})).toString(), 'abcabcabcabc');

// Pooled Buffers never overlap, and a new pool size applies to the next call.
const original = Buffer.poolSize;
const sizes = [0, 1, 7, 8, 9, 100, 1000, 4095, 4096];
const mixed = n => [Buffer.allocUnsafe(n), Buffer.from('x'.repeat(n)), Buffer.from('é'.repeat(n >> 1)), Buffer.from('x'.repeat(n), 'latin1'), Buffer.from(Buffer.alloc(n)), Buffer.concat([Buffer.alloc(n)])];
for (const poolSize of [original, 8192, 100, 0, original]) {
  Buffer.poolSize = poolSize;
  const all = [];
  for (let i = 0; i < 60; i++) {
    const n = sizes[next(sizes.length)];
    for (const b of mixed(n)) {
      assert.ok(Buffer.isBuffer(b));
      assert.strictEqual(b.length, b === all.at(-1) ? -1 : b.byteLength);
      if (poolSize < 200 && n >= 100) assert.strictEqual(b.buffer.byteLength, b.length);
      all.push(b.fill(all.length));
    }
  }
  all.forEach((b, i) => assert.ok(b.every(x => x === (i & 255)), 'overlap at ' + i));
}
assert.strictEqual(Buffer.allocUnsafe(16).byteOffset % 8, 0);
assert.deepStrictEqual([-1, NaN, '5', 2 ** 53].map(n => outcome(() => Buffer.allocUnsafe(n))),
  ['RangeError:ERR_OUT_OF_RANGE', 'RangeError:ERR_OUT_OF_RANGE', 'TypeError:ERR_INVALID_ARG_TYPE', 'RangeError:ERR_OUT_OF_RANGE']);
assert.deepStrictEqual([Buffer.allocUnsafe(2.5).length, Buffer.from('').length, Buffer.from('é').length, Buffer.from('\ud800').toString('hex')], [2, 0, 2, 'efbfbd']);

// The factories also work detached, constructed, copied to another object and inherited.
const { from, alloc, allocUnsafe, concat } = Buffer;
const copied = Object.assign({}, Buffer);
class Sub extends Buffer {}
const makers = [Buffer, copied, Sub, { from, alloc, allocUnsafe, concat }];
for (let i = 0; i < 20; i++) for (const m of makers) {
  assert.ok(Buffer.isBuffer(m.from('abc')) && Buffer.isBuffer(m.alloc(3)) && Buffer.isBuffer(m.allocUnsafe(3)) && Buffer.isBuffer(m.concat([abc])));
  assert.strictEqual(m.from('abc').toString(), 'abc');
  assert.deepStrictEqual([...m.alloc(3)], [0, 0, 0]);
}
assert.strictEqual(from('abc').toString() + alloc(1).length + allocUnsafe(2).length + concat([abc, abc]).length, 'abc1212');
assert.strictEqual(new Buffer.from('ab').toString(), 'ab');
assert.strictEqual(new Buffer.alloc(3).length, 3);
assert.strictEqual(new Buffer.allocUnsafe(3).length, 3);
assert.strictEqual(new Buffer.concat([abc]).toString(), 'abcabc');
assert.strictEqual(Reflect.construct(Buffer.from, ['ab']).toString(), 'ab');
assert.throws(() => new abc.toString(), TypeError);
assert.deepStrictEqual([Buffer.from.name, Buffer.alloc.name, Buffer.allocUnsafe.name, Buffer.concat.name], ['from', 'alloc', 'allocUnsafe', 'concat']);
assert.ok(['from', 'alloc', 'allocUnsafe', 'concat'].every(k => Object.keys(Buffer).includes(k)));
assert.ok(Reflect.ownKeys(Buffer).every(k => typeof k === 'symbol' || /^\w+$/.test(k)));
for (const e of ['utf8', 'utf-8', 'UTF8', 'latin1', 'binary', 'ascii', undefined, null, '']) assert.strictEqual(Buffer.from('az', e).toString(), 'az');
assert.deepStrictEqual([Buffer.from('é', 'latin1'), Buffer.from('ab', 'hex'), Buffer.from('ab', 'utf16le'), Buffer.from(abc, 'hex')].map(b => b.toString('hex')), ['e9', 'ab', '61006200', '616263616263']);
assert.strictEqual(outcome(() => Buffer.from('ab', 'nope')), 'TypeError:ERR_UNKNOWN_ENCODING');
const shared = Buffer.from(abc);
shared[0] = 0;
assert.strictEqual(abc[0], 97);
assert.strictEqual(outcome(() => structuredClone(1, { transfer: [Buffer.from('ab').buffer] })), 'DataCloneError:25');

// Base64 text against Buffer's codec, with WHATWG whitespace, padding and errors.
for (let i = 0; i < 300; i++) {
  const text = String.fromCharCode(...Array.from({ length: next(20) }, () => next(256)));
  const encoded = Buffer.from(text, 'latin1').toString('base64');
  assert.strictEqual(btoa(text), encoded);
  assert.strictEqual(atob(encoded), text);
  assert.strictEqual(atob(encoded.replace(/=+$/, '')), text);
  const at = next(encoded.length + 1);
  assert.strictEqual(atob(' ' + encoded.slice(0, at) + '\t\n\f\r' + encoded.slice(at)), text);
}
assert.deepStrictEqual([btoa(''), atob(''), atob('YQ'), btoa(12), btoa(null), atob(null), btoa('日本'.slice(2) + 'a')], ['', '', 'a', 'MTI=', 'bnVsbA==', '\x9eée', 'YQ==']);
for (const bad of ['a', 'abcde', 'YQ=', '=', '====', 'YQ==YQ==', 'YW=J', 'a-b_', 'é', '日本', 'ab\v=', 'YWJ\0'])
  assert.throws(() => atob(bad), { name: 'InvalidCharacterError' }, bad);
assert.throws(() => btoa('日'), { name: 'InvalidCharacterError' });

class Kid extends Uint8Array {}
for (let i = 0; i < 20; i++) assert.deepStrictEqual([abc, new Uint8Array(1), new Kid(1), 'abc', null, undefined, 1, {}, Object.create(abc), Object.create(Buffer.prototype), new Proxy(abc, {})].map(v => Buffer.isBuffer(v)),
  [true, false, false, false, false, false, false, false, true, true, true]);
for (const [text, plain] of [['', ''], ['plain', 'plain'], ['日本', '日本'], ['\x1b[31mred\x1b[0m', 'red'], ['a\x9b1mb', 'ab'], ['\x1b]8;;http://a\x07x\x1b]8;;\x07', 'x']])
  assert.strictEqual(util.stripVTControlCharacters(text), plain);
assert.strictEqual(outcome(() => util.stripVTControlCharacters(1)), 'TypeError:ERR_INVALID_ARG_TYPE');
for (let i = 0; i < 200; i++) {
  const before = process.hrtime.bigint(), [s, ns] = process.hrtime(), after = process.hrtime.bigint(), d = process.hrtime([s, ns]);
  const at = BigInt(s) * 1000000000n + BigInt(ns);
  assert.ok(Number.isInteger(s) && Number.isInteger(ns) && ns >= 0 && ns < 1e9 && before <= at && at <= after && d[0] === 0 && d[1] >= 0);
}

const table = Array.from({ length: 256 }, (_, n) => { for (let k = 0; k < 8; k++) n = n & 1 ? 0xedb88320 ^ n >>> 1 : n >>> 1; return n >>> 0; });
const crc = (b, value = 0) => { let c = ~value; for (const x of b) c = table[(c ^ x) & 255] ^ c >>> 8; return ~c >>> 0; };
for (const n of [0, 1, 7, 8, 63, 64, 65, 511, 1536, 5000, 100001]) {
  const b = make(n), cut = next(n + 1), start = next(4294967296);
  assert.strictEqual(zlib.crc32(b), crc(b));
  assert.strictEqual(zlib.crc32(b, start), crc(b, start));
  assert.strictEqual(zlib.crc32(b.subarray(cut), zlib.crc32(b.subarray(0, cut))), crc(b));
  assert.strictEqual(zlib.crc32(b.toString()), crc(b));
}
assert.strictEqual(zlib.crc32('é'), crc(Buffer.from('é')));
assert.strictEqual(zlib.crc32(new Uint16Array([1, 2])), crc([1, 0, 2, 0]));
assert.deepStrictEqual([() => zlib.crc32(), () => zlib.crc32(1), () => zlib.crc32('a', -1), () => zlib.crc32('a', 1.5), () => zlib.crc32('a', 'b')].map(outcome),
  ['TypeError:ERR_INVALID_ARG_TYPE', 'TypeError:ERR_INVALID_ARG_TYPE', 'RangeError:ERR_OUT_OF_RANGE', 'RangeError:ERR_OUT_OF_RANGE', 'TypeError:ERR_INVALID_ARG_TYPE']);

// Published vectors, then chunked input, copies and long HMAC keys against the one-shot forms.
const digest = (name, data) => crypto.createHash(name).update(data).digest('hex');
assert.deepStrictEqual(['md5', 'sha1', 'sha256'].map(n => digest(n, 'abc')), ['900150983cd24fb0d6963f7d28e17f72', 'a9993e364706816aba3e25717850c26c9cd0d89d',
  'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad']);
assert.deepStrictEqual(['md5', 'sha1', 'sha256'].map(n => digest(n, '')), ['d41d8cd98f00b204e9800998ecf8427e', 'da39a3ee5e6b4b0d3255bfef95601890afd80709',
  'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855']);
assert.strictEqual(digest('sha1', 'a'.repeat(1000000)), '34aa973cd4c4daa4f61eeb2bdbad27316534016f');
for (const [name, size] of [['md5', 16], ['sha1', 20], ['sha256', 32]]) for (const n of [0, 1, 55, 56, 63, 64, 65, 119, 128, 1000]) {
  const data = make(n), at = next(n + 1), h = crypto.createHash(name).update(data.subarray(0, at)), early = h.copy();
  assert.strictEqual(h.update(data.subarray(at)).digest('hex'), digest(name, data));
  assert.strictEqual(early.digest('hex'), digest(name, data.subarray(0, at)));
  assert.strictEqual(crypto.hash(name, data), digest(name, data));
  const key = make(n), pad = Buffer.alloc(64);
  (n > 64 ? crypto.createHash(name).update(key).digest() : key).copy(pad);
  const inner = crypto.createHash(name).update(pad.map(x => x ^ 0x36)).update(data).digest();
  const expected = crypto.createHash(name).update(pad.map(x => x ^ 0x5c)).update(inner).digest();
  assert.deepStrictEqual(crypto.createHmac(name, key).update(data).digest(), expected);
  assert.strictEqual(expected.length, size);
}
assert.strictEqual(crypto.pbkdf2Sync('password', 'salt', 2, 20, 'sha1').toString('hex'), 'ea6c014dc72d6f8ccd1ed92ace1d41f0d8de8957');
// `buffer.buffer` exposes the pool, so a source can overlap the bytes handed out next.
for (const copy of [s => Buffer.from(s), s => Buffer.concat([s])]) for (const n of [16, 100, 1000]) for (const shift of [1, 8, 9]) {
  const b = Buffer.from('y'), at = b.byteOffset + 8;
  if (at + n + shift > b.buffer.byteLength) continue;
  const source = new Uint8Array(b.buffer, at + shift, n).map((_, i) => i * 7);
  new Uint8Array(b.buffer, at + shift, n).set(source);
  assert.deepStrictEqual([...copy(new Uint8Array(b.buffer, at + shift, n))], [...source]);
}
for (const size of [5n, '5', true, null]) for (const make of [Buffer.alloc, Buffer.allocUnsafe, Buffer.allocUnsafeSlow])
  assert.strictEqual(outcome(() => make(size)), 'TypeError:ERR_INVALID_ARG_TYPE');
console.log('ok');
