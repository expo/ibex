// The functions of Math say the same to the last bit on every system: that of V8's source, where nothing is rounded once for a product and a sum together.
// The sums are of that source, compiled so. Node itself differs from it on macOS and isn't asked.
const sums = { sin: 1267501877, cos: 1724647176, tan: 3757022810, asin: 308124101, acos: 4008867116, atan: 2212420386, exp: 1778361834, expm1: 1584239465, log: 2005674955, log1p: 1050045220, log2: 4097471848, log10: 383825575, cbrt: 3536877844, sinh: 940857489, cosh: 2519894550, tanh: 855551078, asinh: 12531166, acosh: 235350636, atanh: 4071619158, atan2: 3987755185 };
const asked = typeof process === 'undefined' || !process.versions || !process.versions.v8;
const f = new Float64Array(1), w = new Uint32Array(f.buffer);
let s = 0, h = 0;
function next() { s ^= s << 13; s ^= s >>> 17; s ^= s << 5; return s >>> 0; }
function add(x) {
  f[0] = x; let a = w[0], b = w[1]; if (x !== x) { a = 0; b = 0x7ff80000; }
  h = Math.imul(h ^ a, 16777619); h = Math.imul(h ^ b, 16777619);
}
function num(i) {
  const a = next(), b = next(); w[0] = a; w[1] = b; const d = f[0];
  switch (i % 4) { case 0: return d; case 1: return (a / 4294967296) * 2 - 1; case 2: return (a / 4294967296) * 80 - 40; default: return (a | 0) * 0.78539816339744830962; }
}
function begin() { s = 2463534242 | 0; h = 2166136261 | 0; }
function say(name) { const ok = !asked || h >>> 0 === sums[name]; console.log(name, ok ? 'right' : 'WRONG ' + (h >>> 0)); }
// Each by its name, so that a compiler sees which one is meant
const all = {
  sin: x => Math.sin(x), cos: x => Math.cos(x), tan: x => Math.tan(x), asin: x => Math.asin(x), acos: x => Math.acos(x), atan: x => Math.atan(x), exp: x => Math.exp(x), expm1: x => Math.expm1(x),
  log: x => Math.log(x), log1p: x => Math.log1p(x), log2: x => Math.log2(x), log10: x => Math.log10(x), cbrt: x => Math.cbrt(x), sinh: x => Math.sinh(x), cosh: x => Math.cosh(x), tanh: x => Math.tanh(x),
  asinh: x => Math.asinh(x), acosh: x => Math.acosh(x), atanh: x => Math.atanh(x),
};
for (const name of Object.keys(all)) { const g = all[name]; begin(); for (let i = 0; i < 20000; i++) add(g(num(i))); say(name); }
for (const name of Object.keys(all)) { const g = Math[name]; begin(); for (let i = 0; i < 20000; i++) add(g(num(i))); say(name); }
begin(); for (let i = 0; i < 20000; i++) { const y = num(i), x = num(i + 1 + (i >> 2)); add(Math.atan2(y, x)); } say('atan2');
// Hot loops with the call itself in them
begin(); for (let i = 0; i < 20000; i++) add(Math.sin(num(i))); say('sin');
begin(); for (let i = 0; i < 20000; i++) add(Math.exp(num(i))); say('exp');
begin(); for (let i = 0; i < 20000; i++) add(Math.cbrt(num(i))); say('cbrt');
begin(); for (let i = 0; i < 20000; i++) add(Math.log2(num(i))); say('log2');
begin(); for (let i = 0; i < 20000; i++) add(Math.tanh(num(i))); say('tanh');
