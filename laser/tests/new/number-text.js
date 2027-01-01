// Numbers as text: the shortest digits that read back as the same number.
const buf = new DataView(new ArrayBuffer(8));
let seed = 123456789, h = 0, bad = 0, n = 0;
const next = () => (seed = Math.imul(seed ^ (seed >>> 15), 2246822519) + 0x9e3779b9 | 0) >>> 0;
const add = (s) => { for (let i = 0; i < s.length; i++) h = Math.imul(h, 31) + s.charCodeAt(i) | 0; n++; };
const look = (x) => { const s = "" + x; add(s); if (x === x && +s !== x) bad++; };
for (let i = 0; i < 60000; i++) { buf.setUint32(0, next()); buf.setUint32(4, next()); look(buf.getFloat64(0)); }
for (let i = 0; i < 30000; i++) { look(next() / 1000); look((next() % 100000) / 100); look(next() * 1e-12); look(1 / (next() % 5000 + 1)); look(next() * next() * 4096); }
for (let e = 0; e < 2047; e++) for (const m of [0, 1, 2, 0xfffffffe, 0xffffffff]) { buf.setUint32(0, e << 20 | (m > 2 ? 0xfffff : 0)); buf.setUint32(4, m); look(buf.getFloat64(0)); look(-buf.getFloat64(0)); }
for (let e = -330; e < 312; e++) for (const m of ["1", "5", "9.5", "1.7976931348623157", "2.2250738585072014", "9007199254740993", "4.35", "0.1"]) look(Number(m + "e" + e));
console.log(n, h, bad);
console.log([0.1, 0.2 + 0.1, 5e-324, 1.7976931348623157e308, 2.2250738585072014e-308, 123456789012345680000, 1e21, 1.5e21, 1e-7, 1.25e-7, 0.000001, 4.35, 9007199254740993, 2 ** 70, -1.5, 100.25, 1e15, 123456789012345.6, 1e23, 9.5e-5, 2 ** -1074, 2 ** -1022, 299792458.1].join(" "));
console.log([0.1, 1 / 3, 1e21, 5e-324, 12345.678, 1.5e-9, 255, 1e23].map((x) => x.toExponential()).join(" "));
console.log(JSON.stringify([0.1, 1 / 3, -2.5e-8, 1e300]), String(-0.000123), (0.1).toString(), `${1 / 7}`, [1.1, 2.2].join());
