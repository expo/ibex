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

// The URL class keeps an href that is already normal, and joins a request's path to its origin.
{
  const tails = ['/', '//', '/.', '/..', '/%2e', '/%2E%2e/', '%41', '%', '?', '#', "'", '`', '|', ' ', '\t', '{', '^', '~', 'a=1&b=2', 'x/y.z', '\\', '@', ':', 'A'];
  const hash = createHash('sha256');
  for (let i = 0; i < 1500; i++) {
    let s = ['', '/', '/a', '/a/'][next(4)];
    for (let k = next(6); k > 0; k--) s += tails[next(tails.length)];
    const root = ['http://a.b', 'https://a.b:443', 'http://a.b:8080', 'http://A.b', 'http://1.2'][next(5)];
    for (const make of [() => new URL(root + '/' + s), () => new URL(s, root + '/c/d?e#f')]) {
      let u;
      try { u = make(); } catch (e) { u = { href: e.name }; }
      hash.update([u.href, u.host, u.pathname, u.search, u.hash, u.searchParams, u.searchParams?.size].join(' '));
    }
  }
  assert.strictEqual(hash.digest('hex').slice(0, 16), '5c3b2538d014f982');
  // A host that ends in a number is an IPv4 address or an error.
  assert.deepStrictEqual(['1.2', '0x7f.1', '010.1.', '1.2.3.4.5', 'a.1', '1..2', '256.1.1.1', '08', '1.a', '0x'].map(h => URL.parse('http://' + h)?.host),
    ['1.0.0.2', '127.0.0.1', '8.0.0.1', undefined, undefined, undefined, undefined, undefined, '1.a', '0.0.0.0']);
  const fails = f => { try { f(); } catch (e) { return [e.name, e.message, e.code, e.input, e.base]; } };
  assert.deepStrictEqual([() => new URL('nope'), () => new URL({ toString: () => '/x' }, 'bad'), () => { new URL('http://a').href = 'zz'; }, () => new URL()].map(fails), [
    ['TypeError', 'Invalid URL', 'ERR_INVALID_URL', 'nope', undefined], ['TypeError', 'Invalid URL', 'ERR_INVALID_URL', '/x', 'bad'],
    ['TypeError', 'Invalid URL', 'ERR_INVALID_URL', 'zz', undefined], ['TypeError', 'The "url" argument must be specified', 'ERR_MISSING_ARGS', undefined, undefined]]);
  const u = Object.freeze(new URL('http://a.b/?x=1'));
  assert.strictEqual(u.searchParams, u.searchParams);
  u.searchParams.append('y', '2 3');
  assert.strictEqual(u.href, 'http://a.b/?x=1&y=2+3');
  const late = new URL('http://a.b/?x=1');
  late.search = '??z';
  assert.strictEqual(late.searchParams.get('?z'), '');
  late.href = 'http://q/?n=1';
  assert.strictEqual(String(late.searchParams), 'n=1');
}
const query = init => String(new URLSearchParams(init));
assert.throws(() => query({ [Symbol('s')]: 1 }), TypeError);
assert.deepStrictEqual([{ b: 1, 2: 'x', 1: 'y z', a: -0 }, { a: 1.5, b: NaN }, { a: 1e21 }, { a: null, b: [1, 2] }, { get a() { return 'g'; } },
  Object.create({ a: 1 }), { ['__proto__']: 'p' }, { a: '\ud800' }].map(query),
['1=y+z&2=x&b=1&a=0', 'a=1.5&b=NaN', 'a=1e%2B21', 'a=null&b=1%2C2', 'a=g', '', '__proto__=p', 'a=%EF%BF%BD']);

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
// One call site sees a Buffer and a plain Uint8Array. Neither may get the other's methods.
{
  const makers = {
    plain: () => new Uint8Array([104, 105, 106]), from: () => Buffer.from('hij'), view: () => Buffer.from('xhijx').subarray(1, 4),
    alloc: () => Buffer.alloc(3).fill('hij'), unsafe: () => Buffer.allocUnsafe(3).fill('hij'), slow: () => Buffer.allocUnsafeSlow(3).fill('hij'),
  };
  for (const a in makers) for (const b in makers) {
    const site = new Function('x', 'return [x.toString(), x.slice(1).constructor.name, typeof x.readUInt8, x.constructor.name].join()');
    const first = makers[a](), second = makers[b]();
    const expect = kind => kind === 'plain' ? '104,105,106,Uint8Array,undefined,Uint8Array' : 'hij,Buffer,function,Buffer';
    for (const [value, kind] of [[first, a], [second, b], [first, a], [second, b]])
      for (let i = 0; i < 20; i++) assert.strictEqual(site(value), expect(kind), a + ' then ' + b);
  }
}
assert.deepStrictEqual(Reflect.ownKeys(Buffer.prototype).filter(k => String(k).includes('@')), []);
const big = Array.from({ length: 200 }, (_, i) => b.subarray(i % 11));
assert(big.every((p, i) => Object.getPrototypeOf(p) === Buffer.prototype && p.length === 11 - i % 11));
console.log('ok');
