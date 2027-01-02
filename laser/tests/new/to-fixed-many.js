// toFixed, of numbers of all sizes and with ties, in the library and in compiled code. Against Node.
let h = 0, some = [], seed = 12345;
const mix = s => { for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619) >>> 0; };
const next = () => (seed = Math.imul(seed, 1103515245) + 12345 >>> 0) / 4294967296;
const f = new Float64Array(1), u = new Uint32Array(f.buffer);
const list = [0, -0, 0.5, 1.5, 2.5, -2.5, 0.05, 0.25, 0.125, 0.375, 1.005, 1.045, 8.345, 10.235, 9.995, 9.999, 99.995, 999.9995, 0.000001, 1e-7, 1e-10, 123.456, -123.456, 5e-324, 2.2250738585072014e-308,
  4503599627370495.5, 4503599627370496, 9007199254740991, 9007199254740992, 9007199254740993, 1e16, 1.5e17, 123456789012345680000, 999999999999999900000, 1e21, 1.7976931348623157e308, NaN, Infinity, -Infinity, 0.1, 0.7, 4.35, 1.255];
for (const x of list) for (const d of [0, 1, 2, 3, 4, 7, 18, 19, 20, 21, 50, 100]) { const s = x.toFixed(d); mix(s); if (d === 2 || d === 19) some.push(s); }
console.log(some.join(" "), h);
for (let i = 0; i < 60000; i++) {
  u[0] = next() * 4294967296; u[1] = next() * 4294967296; const x = f[0], d = i % 23;
  mix(x.toFixed(d)); mix((next() * 1000).toFixed(i % 4)); mix((Math.floor(next() * 100000) / 1000).toFixed(2)); mix((Math.floor(next() * 4096) / 256 - 8).toFixed(i % 8));
  mix((next() * Math.pow(2, i % 80 - 20)).toFixed(d));
}
console.log(h);
const way = (x, how) => { try { return Reflect.apply(Number.prototype.toFixed, x, how); } catch (e) { return e.name; } };
console.log(way(1.25, []), way(1.25, [1]), way(1.25, ["2"]), way(1.25, [2.9]), way(1.25, [-0.5]), way(1.25, [-1]), way(1.25, [101]), way(Object(2.5), [0]), way("1", [1]), way(1.25, [NaN]));
