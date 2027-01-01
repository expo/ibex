// Typed arrays over buffers: they share memory, can lose it, and what makes them can be anything.
const out = [], say = (...a) => out.push(a.join(' ')), tried = f => { try { return f() } catch (e) { return e.constructor.name } };
// Two types over the same memory in one loop: each write shows in the other.
function both(b, n) { const w = new Uint32Array(b), c = new Uint8Array(b, 0, b.byteLength); let s = 0; for (let k = 0; k < n; k++) for (let i = 0; i < w.length; i++) { w[i] = (w[i] + k * 257) >>> 0; c[i * 4 + 1] ^= 3; s = (s * 31 + w[i] + c[i * 4]) | 0 } return s }
say('both', both(new ArrayBuffer(64), 300));
function floats(b) { const f = new Float64Array(b), u = new Uint32Array(b), i16 = new Int16Array(b, 2, 3); f[0] = 1.5; const a = u[1]; u[1] = 0x40080000; const x = f[0]; i16[0] = -1; return [a, x, u[0], f[0] === f[0], i16.length, i16.byteOffset].join() }
say('floats', floats(new ArrayBuffer(16)));
function part(b, from, n) { const v = new Uint16Array(b, from, n); let s = 0; for (let i = 0; i < v.length; i++) { v[i] += i; s += v[i] } return s + ':' + v.length }
const big = new ArrayBuffer(40); for (let i = 0; i < 200; i++) part(big, 8, 4); say('part', part(big, 8, 4), part(big, 0), part(big, 38), tried(() => part(big, 1)), tried(() => part(big, 8, 100)), tried(() => part(big, 42)), tried(() => part(big, -2)), new Uint8Array(big).join('').length);
// The memory goes away or changes its size in the middle of a loop.
function lose(b, at) { const v = new Int32Array(b); let s = 0, n = 0; for (let i = 0; i < 40; i++) { if (i === at) b.transfer(); v[i & 7] = i; s += v[i & 7] === undefined ? 1000 : v[i & 7]; n += v.length } return s + '/' + n + '/' + v.byteLength }
say('lose', lose(new ArrayBuffer(32), 99), lose(new ArrayBuffer(32), 5), lose(new ArrayBuffer(32), 0));
// What they are made of.
function make(x, a, b) { const v = new Uint8Array(x, a, b); return v.length + ':' + v[0] + ',' + v[1] + ':' + v.byteOffset }
for (const x of [3, 0, '4', 'text', '', null, undefined, true, 2.0, NaN, [1, 2], [1, '7', 'x', null, 3.7, -1], { length: 2, 0: 5 }, { length: '1', 0: '9' }, {}, new Set([4, 5]), new Uint16Array([300, 2]), new Float32Array([1.9, -1]), new ArrayBuffer(3), new Map([[1, 2]]), (function* () { yield 8; yield 9 })(), { [Symbol.iterator]: function* () { yield 6 } }, { valueOf: () => 5 }, x => x]) say('make', typeof x, tried(() => make(x)));
for (const x of [-1, 1.5, 2n, Symbol('s'), Infinity, 1e20, { get length() { throw new SyntaxError('no') } }, { length: -5 }, [1n], [Symbol('t')]]) say('odd', typeof x, tried(() => make(x)));
say('more', tried(() => make(new ArrayBuffer(8), '2', '3')), tried(() => make(new ArrayBuffer(8), 9)), tried(() => make(new ArrayBuffer(8), { valueOf: () => 4 })), tried(() => make([1, 2, 3], 1, 1)), tried(() => make(...[new ArrayBuffer(8), 6])));
const big64 = x => { const v = new BigInt64Array(x); return v.length + ':' + v[0] }; say('big', tried(() => big64(new ArrayBuffer(16))), tried(() => big64([5n, 6n])), tried(() => big64([1])), tried(() => big64(2)));
class Mine extends Uint8Array { sum() { let s = 0; for (let i = 0; i < this.length; i++) s += this[i]; return s } get [Symbol.toStringTag]() { return 'Mine' } }
const mine = b => { const m = new Mine(b, 1); m[0] = 300; return [m.sum(), m.length, m instanceof Mine, m.subarray(1).constructor.name, m.map(x => x + 1).constructor.name].join() }; say('mine', mine(new Uint8Array([1, 2, 3, 4]).buffer));
// Results that go on to where others are.
function mixed(k) { return k % 3 === 0 ? new Uint8Array([k & 255]) : k % 3 === 1 ? new Uint8Array(new ArrayBuffer(4), 1) : [k] } let m = 0; for (let k = 0; k < 600; k++) { const v = mixed(k); v[0] = v[0] + 300; m = (m * 7 + v[0] + v.length) % 1000003 } say('mixed', m);
const hold = { v: new Uint32Array(2) }; for (let i = 0; i < 50; i++) { hold.v = i & 1 ? new Uint32Array(new ArrayBuffer(8 + 4 * i)) : new Uint32Array(3); hold.v[1] = i } hold.v.extra = 'x'; say('hold', hold.v.length, hold.v[1], hold.v.extra, Object.keys(hold.v).join());
const w = new Uint32Array(new Uint8Array([1, 0, 0, 0, 2, 0, 0, 0]).buffer); say('methods', w.map(x => x * 2).join(), w.slice(1).join(), w.subarray(1).byteOffset, w.indexOf(2), [...w].join(), Array.from(w).length, w.fill(3).join(), w.set([9]) === undefined, w[0], new Uint8Array(w.buffer).join(''));
// Another one under the same name, at the end, as that may end compiled code.
{ const Real = globalThis.Uint8Array; globalThis.Uint8Array = function (n) { this.n = n; this[0] = 'fake' }; say('fake', tried(() => { const v = new Uint8Array(new ArrayBuffer(4), 1); return typeof v[0] + v.n?.byteLength })); globalThis.Uint8Array = Real } say('real', make(new ArrayBuffer(5), 1));
console.log(out.join('\n'));
