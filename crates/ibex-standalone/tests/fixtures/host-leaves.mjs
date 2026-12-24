// @ref LLP 0019.003#3-built-in-identity-and-discovery — a short built-in the
// host answers directly must agree with the JavaScript that handles its misses.
import assert from 'node:assert';
import crypto from 'node:crypto';
import path from 'node:path';

const { posix } = path;
const outcome = f => { try { return f(); } catch (e) { return e.name + ':' + e.code; } };

// A two-byte string always misses, so it runs the shim on the same path.
const parts = ['/', '//', '.', '..', 'a', 'b.c', '.h', 'x.', ''];
const mark = '\u65e5';
let seed = 7;
const next = n => (seed = (Math.imul(seed, 48271) >>> 0) % 2147483647) % n;
for (let i = 0; i < 400; i++) {
  let s = '';
  for (let k = next(7); k > 0; k--) s += parts[next(parts.length)];
  const slow = '/' + mark + '/' + s, fast = '/z/' + s;
  const same = (f, name) => assert.equal(f(fast), f(slow).replaceAll(mark, 'z'), name + ' ' + fast);
  for (const name of ['normalize', 'dirname', 'basename', 'extname', 'isAbsolute'])
    same(p => String(posix[name](p)), name);
  same(p => posix.join(p, '..', s), 'join');
  same(p => posix.resolve('/q', p, s.replace(/^\/+/, '')), 'resolve');
  same(p => posix.basename(p + '.js', '.js'), 'suffix');
  same(p => posix.relative(p, p.slice(0, 3) + 'a/b.c'), 'relative');
  same(p => posix.relative(p.slice(0, 3) + 'a/../b.c/', p), 'relative');
}
assert.deepEqual([['/', '/'], ['/', '/a'], ['/a', '/'], ['/a', '/ab'], ['/ab', '/a'], ['/a/b', '/a/b/c'], ['/a/', '/a'], ['a', 'a/b']]
  .map(([from, to]) => posix.relative(from, to)), ['', 'a', '..', '../ab', '../a', 'c', '', 'b']);
assert.equal(posix.join(), '.');
assert.equal(posix.join('', ''), '.');
assert.equal(posix.join('a', '../../b/'), '../b/');
assert.equal(posix.normalize('./'), './');
assert.equal(posix.dirname('//a'), '//');
assert.equal(posix.extname('..'), '');
// On Windows, Node drops the drive and turns the separators around.
const cwd = path.sep === '/' ? process.cwd() : process.cwd().replace(/\\/g, '/').replace(/^[^/]*/, '');
assert.equal(posix.resolve('a'), posix.join(cwd, 'a'));
assert.equal(posix.resolve('x'.repeat(5000), '/b'), '/b');
assert.equal(posix.dirname('/' + 'x'.repeat(5000) + '/b').length, 5001);
for (const bad of [undefined, null, 1, {}, Symbol('s')])
  for (const name of ['normalize', 'join', 'resolve', 'dirname', 'basename', 'extname', 'isAbsolute', 'relative'])
    assert.equal(outcome(() => posix[name](bad)), 'TypeError:ERR_INVALID_ARG_TYPE', name);

// Other callers reach the original function.
assert.deepEqual(['/a/b', 'c'].map(p => posix.dirname(p)), ['/a', '.']);
assert.deepEqual(['/a/b', 'c'].map(posix.isAbsolute), [true, false]);
assert.equal(posix.dirname.call(null, '/a/b'), '/a');
assert.equal(Reflect.apply(posix.join, undefined, ['a', 'b']), 'a/b');
assert.equal(posix.join.bind(null, 'a')('b'), 'a/b');
assert.equal(posix.join(...['a', 'b', 'c']), 'a/b/c');
assert.deepEqual([posix.dirname.name, posix.dirname.length, posix.basename.length], ['dirname', 1, 2]);

// Numbers: hits, coercions the shim performs, and its errors.
const b = Buffer.alloc(16);
const numbers = { Int8: -5, UInt8: 200, Int16LE: -300, Int16BE: -300, UInt16LE: 60000, UInt16BE: 60000,
  Int32LE: -70000, Int32BE: -70000, UInt32LE: 4e9, UInt32BE: 4e9, FloatLE: 1.5, FloatBE: 1.5, DoubleLE: -0.1, DoubleBE: -0.1 };
const view = new DataView(b.buffer, b.byteOffset, b.length);
for (const [name, n] of Object.entries(numbers)) {
  const read = b['read' + name], write = b['write' + name];
  const width = name.startsWith('Double') ? 8 : /8/.test(name) ? 1 : /16/.test(name) ? 2 : 4;
  assert.equal(write.call(b, n, 3), 3 + width);
  assert.equal(read.call(b, 3), n);
  const kind = name.replace(/[LB]E$/, '').replace('UInt', 'Uint').replace(/^(Float|Double)$/, m => m === 'Float' ? 'Float32' : 'Float64');
  assert.equal(view['get' + kind](3, name.endsWith('LE')), n);
  assert.equal(b.subarray(3)['read' + name](), n);
  assert.equal(write.call(b, String(n)), width);
  assert.equal(read.call(b), n);
  assert.equal(outcome(() => read.call(b, 17 - width)), 'RangeError:ERR_OUT_OF_RANGE');
  assert.equal(outcome(() => read.call(b, 1.5)), 'RangeError:ERR_OUT_OF_RANGE');
  assert.equal(outcome(() => read.call(b, '1')), 'TypeError:ERR_INVALID_ARG_TYPE');
  if (!/Float|Double/.test(name)) assert.equal(outcome(() => write.call(b, 1e10)), 'RangeError:ERR_OUT_OF_RANGE');
}

for (const [name, low, high] of [['BigInt64', -(2n ** 63n), 2n ** 63n - 1n], ['BigUInt64', 0n, 2n ** 64n - 1n]])
  for (const end of ['LE', 'BE']) {
    const read = b['read' + name + end], write = b['write' + name + end];
    assert.equal(b['read' + name.replace('UInt', 'Uint') + end], read);
    for (const n of [low, high, 0n, 1n, 2n ** 32n, high - 1n]) {
      assert.equal(write.call(b, n, 5), 13);
      assert.equal(read.call(b, 5), n);
      assert.equal(view['get' + name.replace('UInt', 'Uint')](5, end === 'LE'), n);
      assert.equal(write.call(b, n), 8);
      assert.equal(read.call(b), n);
    }
    for (const n of [low - 1n, high + 1n, 2n ** 70n]) assert.equal(outcome(() => write.call(b, n)), 'RangeError:ERR_OUT_OF_RANGE');
    assert.equal(outcome(() => read.call(b, 9)), 'RangeError:ERR_OUT_OF_RANGE');
    assert.equal(outcome(() => read.call(b, '0')), 'TypeError:ERR_INVALID_ARG_TYPE');
  }

// Text, comparison and lengths.
b.fill(0);
assert.deepEqual([b.write('abc'), b.write('xy', 2), b.write('\u00e9', 5), b.write('zzz', 15), b.write('', 16)], [3, 2, 2, 1, 0]);
assert.equal(b.toString('latin1'), 'abxy\0\u00c3\u00a9\0\0\0\0\0\0\0\0z');
assert.deepEqual([b.write('6162', 'hex'), b.write('cdef', 1, 2), b.write('gh', 1, 'latin1'), b.toString('utf8', 0, 4)], [2, 2, 2, 'aghy']);
assert.equal(outcome(() => b.write('a', 17)), 'RangeError:ERR_OUT_OF_RANGE');
assert.equal(outcome(() => b.write(1)), 'TypeError:ERR_INVALID_ARG_TYPE');
const [t0, t1] = [process.hrtime.bigint(), process.hrtime.bigint()];
assert(typeof t0 === 'bigint' && t1 >= t0 && t1 - t0 < 10n ** 10n);
const text = Buffer.from('h\u00e9llo');
assert.deepEqual([text.toString(), text.toString('latin1', 1, 3), text.toString('hex', 4), text.toString('utf8', 0, 99)],
  ['h\u00e9llo', '\u00c3\u00a9', '6c6f', 'h\u00e9llo']);
assert.equal(outcome(() => text.toString('nope')), 'TypeError:ERR_UNKNOWN_ENCODING');
assert.equal(Buffer.prototype.toLocaleString, Buffer.prototype.toString);
assert(text.equals(Buffer.from('h\u00e9llo')) && !text.equals(b));
assert.equal(text.compare(Buffer.from('h')), 1);
assert.equal(outcome(() => text.equals('h')), 'TypeError:ERR_INVALID_ARG_TYPE');
assert.deepEqual([Buffer.byteLength('h\u00e9'), Buffer.byteLength('\ud800'), Buffer.byteLength('abcd', 'hex'), Buffer.byteLength(b)], [3, 3, 2, 16]);
assert(crypto.timingSafeEqual(text, Buffer.from('h\u00e9llo')) && !crypto.timingSafeEqual(b, Buffer.alloc(16, 1)));
assert.equal(outcome(() => crypto.timingSafeEqual(b, text)), 'RangeError:ERR_CRYPTO_TIMING_SAFE_EQUAL_LENGTH');
const ids = Array.from({ length: 50 }, () => crypto.randomUUID());
assert(new Set(ids).size === 50 && ids.every(id => /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(id)));

// Identical values pass. A miss compares and reports as before.
assert.equal(assert.strictEqual(NaN, NaN), undefined);
assert.strictEqual('ab', 'abc'.slice(0, 2));
for (const [x, y] of [[0, -0], [1, '1'], [{}, {}], [1n, 1]])
  assert.equal(outcome(() => assert.strictEqual(x, y)), 'AssertionError:ERR_ASSERTION');
assert.equal(outcome(() => assert.strictEqual(1)), 'TypeError:ERR_MISSING_ARGS');
console.log('ok');
