// One part for each thing that is held in s/typed.lsrr: it goes wrong if that is not held and something is collected meanwhile.
const junk = () => { let l = []; for (let i = 0; i < 60; i++) l.push({ i, s: 'x' + i, a: [i, i + 1] }); return l.length };
const show = x => typeof x === 'bigint' ? x + 'n' : ArrayBuffer.isView(x) ? x.constructor.name + '(' + Array.from(x, show).join() + ')' : Array.isArray(x) ? '[' + x.map(show).join() + ']' : typeof x === 'string' ? JSON.stringify(x) : String(x);
const t = (name, f) => { let r; try { r = show(f()) } catch (e) { r = e.name + ': ' + e.message } console.log(name, r) };
const v = x => ({ valueOf() { junk(); return x } });
// transfer: what is new, while the views are looked for
t('transfer', () => { const l = []; for (let i = 0; i < 30; i++) { const a = new Uint8Array(40).fill(i), b = a.buffer, s = [new Uint8Array(b, 3), new Int16Array(b)]; const n = b.transfer(50); junk(); l.push(new Uint8Array(n)[39], new Uint8Array(n).length, s[0].length + s[1].length) } return l });
// the prototype that a getter has just made
for (const [name, args] of [['number', () => [3]], ['list', () => [[v(1), v(2)]]], ['like', () => [{ length: 2, 0: v(1), 1: v(2) }]], ['set', () => [new Set([v(1), v(2)])]], ['view', () => [new ArrayBuffer(8), v(1), v(2)]], ['other', () => [new Int16Array([5, 6])]]])
  t('prototype ' + name, () => { const l = []; for (let i = 0; i < 12; i++) { const N = function () {}.bind(); Object.defineProperty(N, 'prototype', { get() { const p = Object.create(Uint8Array.prototype, { tag: { value: 'tag' + i } }); junk(); return p } }); const r = Reflect.construct(Uint8Array, args(), N); junk(); l.push(r.tag, r.length, r.at(-1)) } return l });
t('prototype buffer', () => { const l = []; for (let i = 0; i < 12; i++) { const N = function () {}.bind(); Object.defineProperty(N, 'prototype', { get() { const p = Object.create(ArrayBuffer.prototype, { tag: { value: 'tag' + i } }); junk(); return p } }); const r = Reflect.construct(ArrayBuffer, [5], N); junk(); l.push(r.tag, r.byteLength) } return l });
// what is being filled, and the list that it comes from
t('like', () => new Float64Array({ length: 40, ...Array.from({ length: 40 }, (_, i) => v(i)) }));
t('set', () => new Float64Array(new Set(Array.from({ length: 40 }, (_, i) => v(i)))));
t('generator', () => new Int16Array((function* () { for (let i = 0; i < 30; i++) yield v(i) })()));
t('generator of big ones', () => new BigInt64Array((function* () { for (let i = 0n; i < 30n; i++) yield { valueOf() { junk(); return i } } })()));
t('of', () => Int32Array.of(...Array.from({ length: 30 }, (_, i) => v(i))));
t('from', () => Int32Array.from(new Set(Array.from({ length: 30 }, (_, i) => ({ i }))), o => { junk(); return o.i }));
t('from without a function', () => Int32Array.from(new Set(Array.from({ length: 30 }, (_, i) => v(i)))));
t('from big', () => BigInt64Array.from(new Set(Array.from({ length: 30 }, (_, i) => BigInt(i))), function (x, i) { junk(); return x + BigInt(i) }));
// something that isn't an object is made one, and nobody else has that
Object.defineProperty(Number.prototype, 'length', { configurable: true, get() { junk(); return 3 } }); for (let i = 0; i < 3; i++) Object.defineProperty(Number.prototype, i, { configurable: true, get() { junk(); return v(Number(this) + i) } });
t('from number', () => Int32Array.from(500)); t('from number with a function', () => Int32Array.from(500, x => { junk(); return x * 2 })); t('set number', () => { const a = new Int32Array(4); a.set(700, 1); return a });
for (const k of ['length', '0', '1', '2']) delete Number.prototype[k];
// what a function is handed, and what it gave
const B = () => BigInt64Array.from({ length: 30 }, (_, i) => BigInt(i) * 12345678901234567n);
t('every', () => { const l = []; B().every(x => { junk(); l.push(x); return true }); return l });
t('find', () => B().find(function (x, i) { x = null; arguments[0] = null; arguments[2] = null; junk(); return i === 20 }));
t('findLast', () => B().findLast(function (x, i) { x = null; junk(); return i === 20 }));
t('forEach', () => { const l = []; B().forEach((x, i, a) => { junk(); l.push(x + BigInt(a.length)) }); return l });
t('reduce', () => B().reduce((a, x) => { junk(); return a + x })); t('reduce text', () => B().reduce((a, x) => { junk(); return a + ':' + x }, '')); t('reduceRight', () => B().reduceRight((a, x, i) => { junk(); return a + x * BigInt(i) }));
t('map', () => B().map((x, i) => { junk(); return x + 1n })); t('map text', () => new Float64Array(20).fill(3).map((x, i) => { junk(); return { valueOf() { junk(); return x * i } } })); t('filter', () => B().filter((x, i) => { junk(); return i % 3 }));
t('sort', () => B().sort((x, y) => { junk(); return x < y ? 1 : -1 })); t('toSorted', () => B().toSorted((x, y) => { junk(); return x < y ? 1 : -1 })); t('toSorted value', () => Float64Array.of(4, 2, 8, 1, 9).toSorted((x, y) => v(x - y)));
// what the program's own classes make
class Mine extends Int32Array { constructor(...a) { super(...a); junk() } } t('map of a class', () => new Mine([1, 2, 3]).map(x => { junk(); return x * 2 })); t('slice of a class', () => new Mine([1, 2, 3]).slice(1)); t('subarray of a class', () => { const l = []; for (let i = 0; i < 9; i++) { const a = new Mine([1, 2, 3, i]).subarray(1); junk(); l.push(a, a.buffer.byteLength) } return l }); t('of a class', () => Mine.of(v(1), v(2), v(3))); t('from a class', () => Mine.from([1, 2, 3], x => { junk(); return v(x) }));
t('species', () => { const l = []; for (let i = 0; i < 9; i++) { const a = new Int8Array([1, 2, 3]); Object.defineProperty(a, 'constructor', { get() { return { get [Symbol.species]() { const f = class extends Int8Array { constructor(...a) { junk(); super(...a); this.tag = i } }; junk(); return f } } } }); const s = a.slice(1), m = a.map(x => { junk(); return x + i }); l.push(s.tag, s, m.tag, m) } return l });
t('join', () => Int8Array.of(1, 2, 3).join({ toString() { junk(); return '<' + junk() + '>' } }));
t('encode', () => new TextEncoder().encode({ toString() { junk(); return 'né' + junk() } })); t('into', () => { const u = new Uint8Array(8), r = new TextEncoder().encodeInto('né' + junk(), u); return [r.read, r.written, u] });
t('decoder', () => { const d = new TextDecoder({ toString() { junk(); return 'utf-' + (junk() - 52) } }, { get fatal() { junk(); return true }, get ignoreBOM() { junk(); return true } }); junk(); const l = []; for (let i = 0; i < 9; i++) { l.push(d.decode(new Uint8Array([97, 0xf0, 0x9f]), { get stream() { junk(); return true } })); junk(); l.push(d.decode(new Uint8Array([0x98, 0x80 + i]))) } return [d.encoding, d.fatal, d.ignoreBOM, l.join()] });
t('views', () => { const l = []; for (let i = 0; i < 20; i++) { let a = Uint8Array.of(i, 2, 3).subarray(1); junk(); l.push(a[0], a.buffer.byteLength, a.byteOffset); let b = new Uint8Array([i, 7]).buffer; junk(); l.push(new Uint8Array(b)[0]) } return l });
t('new target', () => { const l = [], N = i => { const f = function () {}.bind(); f.prototype = { tag: 'n' + i }; return f }; for (let i = 0; i < 12; i++) { l.push(Reflect.construct(ArrayBuffer, [v(5)], N(i)).tag, Reflect.construct(DataView, [new ArrayBuffer(8), v(1), v(2)], N(i)).tag, Reflect.construct(TextDecoder, [{ toString() { junk(); return 'utf-8' } }, { get fatal() { junk(); return true } }], N(i)).tag) } return l });
