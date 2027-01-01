// Sorting: by the numbers and by functions, short and long.
let seed = 99; const rnd = n => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n };
const KINDS = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array]; if (typeof Float16Array !== 'undefined') KINDS.push(Float16Array);
const sum = a => { let h = 0; for (let i = 0; i < a.length; i++) h = (Math.imul(h, 31) + (typeof a[i] === 'bigint' ? Number(BigInt.asIntN(32, a[i])) : Number.isNaN(a[i]) ? 77 : Object.is(a[i], -0) ? 5 : (a[i] * 8) | 0)) | 0; return h };
const show = x => typeof x === 'bigint' ? x + 'n' : Object.is(x, -0) ? '-0' : String(x);
for (const K of KINDS) {
  const big = K.name.startsWith('Big'), real = K.name.startsWith('Float'); let h = 0, wrong = 0;
  const pick = () => { const x = [rnd(256) - 128, rnd(65536) - 32768, rnd(2 ** 24) * 256 - 2 ** 31, rnd(5)][rnd(4)]; if (big) return BigInt(x) * (rnd(2) ? 1n : 4294967296n); return real ? [x, x / 7, -0, 0, NaN, Infinity, -Infinity, 5e-324, -5e-324, x * 1e30, -x * 1e-30][rnd(11)] : x };
  const before = (a, b) => a < b ? true : a > b ? false : Object.is(a, -0) && Object.is(b, 0) ? true : b !== b && a === a;
  for (const n of [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 12, 16, 17, 31, 32, 33, 63, 64, 65, 100, 255, 256, 257, 300, 1000, 2000]) for (let k = 0; k < (n < 100 ? 4 : 1); k++) {
    const a = K.from({ length: n }, pick), b = a.slice(), r = a.sort(); if (r !== a) wrong++;
    for (let i = 1; i < n; i++) if (before(a[i], a[i - 1])) wrong++;
    const c = b.toSorted((x, y) => x < y ? -1 : x > y ? 1 : x === y ? 0 : (x !== x) - (y !== y)), d = b.toSorted((x, y) => x < y ? 1 : x > y ? -1 : x === y ? 0 : (y !== y) - (x !== x)), e = b.toSorted(); h = (Math.imul(h, 31) + sum(a) + sum(c) * 3 + sum(d) * 5 + sum(e)) | 0; if (sum(e) !== sum(a)) wrong++;
  }
  console.log(K.name, h, wrong, Array.from(K.from([3, 1, 2, 0, 1, 3, 1].map(x => big ? BigInt(x) : x)).sort(), show).join());
}
{ const a = new Float64Array([0, -0, NaN, 1, -0, 0, -1]); console.log(Array.from(a.sort(), show).join()); const v = new DataView(a.buffer); v.setUint32(0, 0xfff80000, false); console.log(Array.from(a.sort(), show).join()); const f = new Float32Array([1, 0, -0, 2]); console.log(Array.from(f.sort(), show).join()) }
// equal ones keep their order: the order is in the part that the function doesn't look at
for (const n of [2, 3, 5, 10, 11, 40, 200, 1000]) { const a = Int32Array.from({ length: n }, (_, i) => rnd(4) * 10000 + i); a.sort((x, y) => ((x / 10000) | 0) - ((y / 10000) | 0)); let ok = true; for (let i = 1; i < n; i++) if (a[i] <= a[i - 1]) ok = false; console.log('stable', n, ok) }
// functions that answer with strange things
for (const [name, f] of [['nothing', () => {}], ['text', (a, b) => String(a - b)], ['true', (a, b) => a > b], ['big', (a, b) => 1], ['minus', () => -1], ['object', (a, b) => ({ valueOf: () => { const l = []; for (let i = 0; i < 9; i++) l.push([i]); return a - b } })], ['nan', () => NaN]]) { const a = Uint8Array.of(5, 3, 9, 1, 7); console.log(name, name === 'big' || name === 'minus' || name === 'true' ? a.sort(f).length : a.sort(f).join()) }
for (const f of [() => { throw new Error('stop') }, () => Symbol(), () => 5n]) { const a = Uint8Array.of(5, 3, 9); try { a.sort(f); console.log('no') } catch (e) { console.log(e.name, a.join()) } }
{ const a = Int32Array.of(4, 2, 3, 1); let k = 0; a.sort((x, y) => { if (k++ === 1) a.fill(9); return x - y }); console.log('written meanwhile', a.join()); const b = Int16Array.of(4, 2, 3, 1), l = []; b.sort(function (x, y) { l.push(this === undefined || this === globalThis, arguments.length); return x - y }); console.log(l.slice(0, 4).join(), b.join()); const o = Uint8Array.of(3, 1, 2); console.log(o.toSorted().join(), o.join(), o.toSorted((a, b) => b - a).join()) }
{ const b = new ArrayBuffer(64), a = new Float32Array(b, 4, 9), all = new Float32Array(b); all.fill(7); a.set([3, 1, 2, 9, 8, -1, 0, 5, 4]); a.sort(); console.log(all.join()) }
