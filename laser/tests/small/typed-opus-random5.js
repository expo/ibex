// Every kind to every other kind, many lengths and places, and views that lie over each other. Prints sums.
const KINDS = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array]; if (typeof Float16Array !== 'undefined') KINDS.push(Float16Array);
KINDS.splice(0, 6); // the others are in random3.js
let seed = 778; const rnd = n => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n };
const isBig = K => K === BigInt64Array || K === BigUint64Array;
const F = new Float64Array(1), W = new Int32Array(F.buffer);
const one = x => { if (typeof x === 'bigint') return Number(BigInt.asIntN(32, x)) ^ Number(BigInt.asIntN(32, x >> 32n)); if (typeof x !== 'number') return x === undefined ? 3 : 4; if (x !== x) return 11; F[0] = x; return W[0] ^ Math.imul(W[1], 17) };
const sum = a => { let h = a.length; for (let i = 0; i < a.length; i++) h = (Math.imul(h, 31) + one(a[i])) | 0; return h };
const ODD = [0, -0, 1, -1, 0.5, -0.5, 1.5, 2.5, 127, 128, 255, 256, 254.5, 255.5, -128, -129, 32767, 32768, 65535, 65536, 2147483647, 2147483648, 4294967295, 4294967296, -2147483648, -2147483649, 1e10, -1e10, 1e20, 1e300, NaN, Infinity, -Infinity, 65504, 65520, 65519, 6e-8, 3e-8, 2.98e-8, 1e-45, 1e-46, 3.4028235e38, 3.5e38, 2 ** 53, 2 ** 63, 2 ** 64, -(2 ** 63), 1.0009765625, 1.00048828125, 1.00146484375];
const number = () => rnd(3) ? ODD[rnd(ODD.length)] : [rnd(256), rnd(65536) - 32768, rnd(1 << 24) / 1024, (rnd(1 << 24) - (1 << 23)) * 1024][rnd(4)];
const any = K => isBig(K) ? BigInt(rnd(1 << 24)) * [1n, -1n, 1n << 40n, 12345678901234567n][rnd(4)] : number();
const LEN = [0, 1, 2, 3, 7, 8, 9, 15, 16, 17, 31, 32, 33, 63, 64, 65, 70]; const len = () => rnd(60) ? rnd(3) ? rnd(71) : LEN[rnd(LEN.length)] : 1000 + rnd(3000);
const place = n => [rnd(n + 1), -rnd(n + 2), n + rnd(5), rnd(n + 1) + 0.5, NaN, undefined, -Infinity, Infinity, '3', -0][rnd(rnd(3) ? 2 : 10)];
const t = f => { try { return f() } catch (e) { return e.name } }; const fold = r => typeof r === 'object' && r && r.length !== undefined ? sum(r) : typeof r === 'string' ? sum(Array.from(r, c => c.charCodeAt(0))) : one(r);
const make = (K, n) => { const a = new K(n); for (let i = 0; i < n; i++) a[i] = any(K); return a };
// the methods with odd places
for (const K of KINDS) { const out = []; for (const name of ['fill', 'copyWithin', 'slice', 'subarray', 'indexOf', 'lastIndexOf', 'includes', 'at', 'with', 'join', 'reverse', 'toReversed', 'set']) { let h = 0; for (let k = 0; k < 150; k++) { const n = len(), a = make(K, n), p = place(n), q = place(n), x = rnd(2) && n ? a[rnd(n)] : any(K); if (x <= -1 && K.name === 'Float16Array') continue; /* which Node doesn't find */
  const r = t(() => name === 'fill' ? a.fill(x, p, q) : name === 'copyWithin' ? a.copyWithin(p, q, place(n)) : name === 'with' ? a.with(p, x) : name === 'join' ? a.subarray(0, 40).join([',', '', '--', undefined][rnd(4)]) : name === 'reverse' || name === 'toReversed' ? a[name]() : name === 'at' ? a.at(p) : name === 'set' ? (a.set(a.subarray(p, q), rnd(5)), 1) : name.endsWith('dexOf') || name === 'includes' ? rnd(3) ? a[name](x, p) : a[name](x) : a[name](p, q)); h = (Math.imul(h, 31) + (typeof r === 'boolean' ? +r : fold(r)) + sum(a)) | 0 } out.push(h) } console.log(K.name, out.join()) }
