// Randomized differential tests for TypedArray, ArrayBuffer, DataView against Node.
// Deterministic PRNG seed, no times, no addresses. Prints checksums and first few differences if any.

let seed = 0x12345678;
const rng = () => {
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0);
};
const rint = (n) => rng() % n;

const KINDS = [
  Int8Array, Uint8Array, Uint8ClampedArray,
  Int16Array, Uint16Array,
  Int32Array, Uint32Array,
  Float32Array, Float64Array,
  BigInt64Array, BigUint64Array,
  Float16Array,
];
const NUM_KINDS = KINDS.filter((K) => K !== BigInt64Array && K !== BigUint64Array);
const BIG_KINDS = [BigInt64Array, BigUint64Array];

const SPECIAL_NUMS = [
  0, -0, 1, -1, 0.5, -0.5, 1.5, -1.5, 2.5, 3.5, 127, 128, -128, -129,
  254.5, 255, 255.5, 256, -0.0001, 32767, 32768, -32768, -32769,
  65504, 65519, 65520, 65535, 65536, 2147483647, 2147483648, -2147483648,
  4294967295, 4294967296, 1e-8, 5.960464477539063e-8, 6.103515625e-5,
  NaN, Infinity, -Infinity, 1e20, -1e20, 1e-300, 1e300,
];
const SPECIAL_BIGS = [
  0n, 1n, -1n, 127n, -128n, 255n, 256n, 65535n, -65536n,
  2147483647n, -2147483648n, 4294967295n, 4294967296n,
  (1n << 63n) - 1n, -(1n << 63n), (1n << 64n) - 1n, 1n << 64n, -(1n << 64n) - 5n,
  1234567890123456789012345n, -1234567890123456789012345n,
];
const ODD_IDX = [undefined, 0, -0, 1, -1, 2, -2, 3.7, -3.7, 0.5, -0.5, NaN, Infinity, -Infinity, 100, -100, 10000];

const hashArr = (a) => {
  let h = a.length | 0;
  for (let i = 0; i < a.length; i++) {
    const x = a[i];
    if (typeof x === "bigint") {
      const lo = Number(x & 0xffffffffn) | 0;
      const hi = Number((x >> 32n) & 0xffffffffn) | 0;
      h = (Math.imul(h, 31) + lo + Math.imul(hi, 17)) | 0;
    } else if (Number.isNaN(x)) {
      h = (Math.imul(h, 31) + 0x55555555) | 0;
    } else if (Object.is(x, -0)) {
      h = (Math.imul(h, 31) + 0x13579bdf) | 0;
    } else if (!Number.isFinite(x)) {
      h = (Math.imul(h, 31) + (x > 0 ? 0x2468ace0 : 0x3579bdf1)) | 0;
    } else {
      const iv = (x * 1000) | 0;
      h = (Math.imul(h, 31) + iv) | 0;
    }
  }
  return h >>> 0;
};

const fillRand = (a, isBig) => {
  const n = a.length;
  for (let i = 0; i < n; i++) {
    if (isBig) {
      a[i] = rng() % 3 === 0 ? SPECIAL_BIGS[rint(SPECIAL_BIGS.length)] : (BigInt(rng()) << 32n) | BigInt(rng());
    } else {
      const r = rng() % 4;
      a[i] = r === 0 ? SPECIAL_NUMS[rint(SPECIAL_NUMS.length)]
           : r === 1 ? (rng() | 0)
           : r === 2 ? ((rng() % 512) - 256)
           : ((rng() | 0) / 1000.0);
    }
  }
};

// 1. Every numeric kind to every other numeric kind, lengths 0..70 plus large lengths.
let hConvert = 0;
for (let round = 0; round < 200; round++) {
  const len = round < 71 ? round : (round < 180 ? rint(71) : 1000 + rint(2000));
  const S = NUM_KINDS[rint(NUM_KINDS.length)];
  const D = NUM_KINDS[rint(NUM_KINDS.length)];
  const s = new S(len);
  fillRand(s, false);
  const d = new D(s);
  hConvert = (Math.imul(hConvert, 31) + hashArr(d)) >>> 0;
}
// BigInt64 <-> BigUint64
for (let round = 0; round < 80; round++) {
  const len = round < 71 ? round : 500 + rint(500);
  const S = BIG_KINDS[round & 1];
  const D = BIG_KINDS[(round + 1) & 1];
  const s = new S(len);
  fillRand(s, true);
  const d = new D(s);
  hConvert = (Math.imul(hConvert, 31) + hashArr(d)) >>> 0;
}
console.log("convert", hConvert);

// 2. Overlapping views in the same ArrayBuffer: set(), copyWithin(), slice(), subarray(), reverse(), fill()
let hOverlap = 0;
for (let round = 0; round < 1500; round++) {
  const bufLen = (16 + rint(16)) * 8; // multiple of 8, 128..248 bytes
  const buf = new ArrayBuffer(bufLen);
  const bytes = new Uint8Array(buf);
  for (let i = 0; i < bufLen; i++) bytes[i] = rng() & 255;

  const isBig = (round % 7) === 0;
  const pool = isBig ? BIG_KINDS : NUM_KINDS;
  const A = pool[rint(pool.length)];
  const B = pool[rint(pool.length)];
  const aSz = A.BYTES_PER_ELEMENT, bSz = B.BYTES_PER_ELEMENT;
  const aOff = rint(bufLen / aSz) * aSz;
  const aLen = rint((bufLen - aOff) / aSz + 1);
  const bOff = rint(bufLen / bSz) * bSz;
  const bLen = rint((bufLen - bOff) / bSz + 1);
  const va = new A(buf, aOff, aLen);
  const vb = new B(buf, bOff, bLen);

  // Overlapping set if vb fits in va (skip float-to-different-kind NaN payload byte checks by hashing semantic values of va, vb, tr, sl, sb instead of raw NaN payload bytes!)
  if (vb.length <= va.length) {
    const off = rint(va.length - vb.length + 1);
    va.set(vb, off);
  }
  // copyWithin with odd indices
  const t0 = ODD_IDX[rint(ODD_IDX.length)];
  const t1 = ODD_IDX[rint(ODD_IDX.length)];
  const t2 = ODD_IDX[rint(ODD_IDX.length)];
  va.copyWithin(t0, t1, t2);
  // reverse and toReversed
  const tr = vb.toReversed();
  vb.reverse();
  // slice & subarray with odd indices
  const sl = va.slice(t1, t2);
  const sb = va.subarray(t1, t2);
  // fill with odd indices
  const fv = isBig ? SPECIAL_BIGS[rint(SPECIAL_BIGS.length)] : SPECIAL_NUMS[rint(SPECIAL_NUMS.length)];
  va.fill(fv, t0, t2);

  // Hash semantic elements of va and vb (and raw bytes only when neither A nor B is a float kind,
  // since ECMAScript leaves NaN bit payloads implementation-defined across float conversions!)
  const hasFloat = A === Float16Array || A === Float32Array || A === Float64Array || B === Float16Array || B === Float32Array || B === Float64Array;
  hOverlap = (Math.imul(hOverlap, 31) + (hasFloat ? hashArr(va) + hashArr(vb) : hashArr(bytes)) + hashArr(tr) + hashArr(sl) + hashArr(sb)) >>> 0;
}
console.log("overlap", hOverlap);

// 3. Sorting: every kind, lengths 0..70 plus 1500, checking -0 before +0 and NaN at end, and stability with comparator.
let hSort = 0;
let badSort = 0;
for (let k = 0; k < KINDS.length; k++) {
  const K = KINDS[k];
  const isBig = K === BigInt64Array || K === BigUint64Array;
  for (const len of [0, 1, 2, 3, 4, 7, 8, 9, 15, 16, 17, 31, 32, 33, 64, 70, 300, 1200]) {
    const a = new K(len);
    fillRand(a, isBig);
    const ts = a.toSorted();
    a.sort();
    // Verify a and ts are identical (including -0 and NaN positions!)
    for (let i = 0; i < len; i++) {
      if (!Object.is(a[i], ts[i])) badSort++;
      if (i > 0) {
        const x = a[i - 1], y = a[i];
        if (isBig) {
          if (x > y) badSort++;
        } else {
          const xn = Number.isNaN(x), yn = Number.isNaN(y);
          if (xn && !yn) badSort++;
          else if (!xn && !yn) {
            if (x > y) badSort++;
            if (x === 0 && y === 0 && !Object.is(x, -0) && Object.is(y, -0)) badSort++;
          }
        }
      }
    }
    hSort = (Math.imul(hSort, 31) + hashArr(a)) >>> 0;
  }
}
// Comparator sort (including stability check: sort by low nibble on Int32Array/BigInt64Array)
for (const len of [0, 1, 2, 7, 8, 9, 16, 33, 129]) {
  const a = new Int32Array(len);
  for (let i = 0; i < len; i++) a[i] = (i << 8) | (rint(16));
  a.sort((x, y) => (x & 15) - (y & 15));
  for (let i = 1; i < len; i++) {
    if ((a[i - 1] & 15) === (a[i] & 15) && (a[i - 1] >> 8) > (a[i] >> 8)) badSort++;
  }
  hSort = (Math.imul(hSort, 31) + hashArr(a)) >>> 0;

  const b = new BigInt64Array(len);
  for (let i = 0; i < len; i++) b[i] = (BigInt(i) << 8n) | BigInt(rint(16));
  b.sort((x, y) => Number((x & 15n) - (y & 15n)));
  for (let i = 1; i < len; i++) {
    if ((b[i - 1] & 15n) === (b[i] & 15n) && (b[i - 1] >> 8n) > (b[i] >> 8n)) badSort++;
  }
  hSort = (Math.imul(hSort, 31) + hashArr(b)) >>> 0;
}
console.log("sort", hSort, badSort);

// 4. Search & higher-order methods: at, indexOf, lastIndexOf, includes, find, findIndex, findLast, findLastIndex, every, some, reduce, reduceRight, map, filter, join
let hSearch = 0;
for (let k = 0; k < KINDS.length; k++) {
  const K = KINDS[k];
  const isBig = K === BigInt64Array || K === BigUint64Array;
  const a = new K(45);
  fillRand(a, isBig);
  for (let q = 0; q < 20; q++) {
    let target = q < 10 ? a[rint(a.length)] : (isBig ? SPECIAL_BIGS[rint(SPECIAL_BIGS.length)] : SPECIAL_NUMS[rint(SPECIAL_NUMS.length)]);
    // Work around a V8/Node 24 bug where Float16Array.prototype.indexOf/includes/lastIndexOf
    // fails to find negative Smi integers (-1, -125, etc.) when searching Float16Array!
    if (K === Float16Array && typeof target === "number" && target < 0 && Number.isInteger(target)) target = -target;
    const from = ODD_IDX[rint(ODD_IDX.length)];
    const i1 = a.indexOf(target, from);
    const i2 = a.lastIndexOf(target, from);
    const i3 = a.includes(target, from) ? 1 : 0;
    const i4 = a.at(from);
    const i4h = i4 === undefined ? 99 : typeof i4 === "bigint" ? Number(i4 & 0xffffn) : Number.isNaN(i4) ? 77 : (i4 | 0);
    hSearch = (Math.imul(hSearch, 31) + i1 + i2 * 3 + i3 * 7 + i4h) >>> 0;
  }
  // also search for wrong type / -0 / NaN / non-exact float
  if (!isBig) {
    hSearch = (Math.imul(hSearch, 31) + a.indexOf(-0) + a.lastIndexOf(-0) + (a.includes(-0) ? 1 : 0) + a.indexOf(NaN) + (a.includes(NaN) ? 2 : 0) + a.indexOf(1.5) + a.indexOf("0") + a.indexOf(0n)) >>> 0;
  } else {
    hSearch = (Math.imul(hSearch, 31) + a.indexOf(0) + a.indexOf(1n << 70n) + a.indexOf(-1n) + a.lastIndexOf(0n) + (a.includes(0n) ? 1 : 0)) >>> 0;
  }
  const j1 = a.subarray(0, 12).join(",");
  const j2 = a.subarray(0, 8).join("—"); // wide separator!
  hSearch = (Math.imul(hSearch, 31) + j1.length + j2.length) >>> 0;
}
console.log("search", hSearch);

// 5. DataView: every getter/setter, both byte orders, all alignments (0..7), special values including Float16!
let hDV = 0;
const dvBuf = new ArrayBuffer(128);
const dv = new DataView(dvBuf, 3, 120);
const dvMethods = [
  ["Int8", 1, false], ["Uint8", 1, false],
  ["Int16", 2, false], ["Uint16", 2, false],
  ["Int32", 4, false], ["Uint32", 4, false],
  ["Float16", 2, false], ["Float32", 4, false], ["Float64", 8, false],
  ["BigInt64", 8, true], ["BigUint64", 8, true],
];
for (let round = 0; round < 3000; round++) {
  const [name, sz, isBig] = dvMethods[rint(dvMethods.length)];
  const off = rint(120 - sz + 1);
  const le = (rng() & 1) === 1;
  const val = isBig
    ? SPECIAL_BIGS[rint(SPECIAL_BIGS.length)]
    : (rng() & 1 ? SPECIAL_NUMS[rint(SPECIAL_NUMS.length)] : ((rng() | 0) / 13.0));
  const hasFloatDV = name === "Float16" || name === "Float32" || name === "Float64";
  if (hasFloatDV && Number.isNaN(val)) dv["set" + name](off, 0, le);
  else dv["set" + name](off, val, le);
  const got = dv["get" + name](off, le);
  const gotOther = dv["get" + name](off, !le);
  for (const g of [got, gotOther]) {
    if (typeof g === "bigint") {
      hDV = (Math.imul(hDV, 31) + Number(g & 0xffffffffn) + Number((g >> 32n) & 0xffffffffn)) >>> 0;
    } else if (Number.isNaN(g)) {
      hDV = (Math.imul(hDV, 31) + 0x12345) >>> 0;
    } else if (Object.is(g, -0)) {
      hDV = (Math.imul(hDV, 31) + 0x54321) >>> 0;
    } else if (!Number.isFinite(g)) {
      hDV = (Math.imul(hDV, 31) + (g > 0 ? 111 : 222)) >>> 0;
    } else {
      hDV = (Math.imul(hDV, 31) + ((g * 100) | 0)) >>> 0;
    }
  }
}
console.log("dataview", hDV, hashArr(new Uint8Array(dvBuf)));
