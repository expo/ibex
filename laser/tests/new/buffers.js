// Buffers, their views, and memory that is taken away.
const b = new ArrayBuffer(16), u8 = new Uint8Array(b), f64 = new Float64Array(b, 8, 1), dv = new DataView(b);
u8.set([1, 2, 3, 4, 5, 6, 7, 8]); f64[0] = Math.PI; console.log(dv.getUint32(0), dv.getUint32(0, true), dv.getFloat64(8, true), dv.getInt16(1));
dv.setFloat32(0, 1.5); dv.setBigInt64(8, -2n, true); console.log([...u8.subarray(0, 4)], new BigInt64Array(b, 8)[0], new BigUint64Array(b, 8)[0]);
const half = new Float16Array([1, 0.1, 65504, 65520, 1e-8, -0, NaN]); console.log(half, half.BYTES_PER_ELEMENT, Math.f16round(0.1)); dv.setFloat16(0, 2.5); console.log(dv.getFloat16(0), dv.getUint16(0));
const t = b.transfer(24); console.log(b.detached, b.byteLength, u8.length, u8.byteOffset, u8[0], t.byteLength, new Uint8Array(t)[1], t.transfer(4).byteLength, t.detached);
for (const f of [() => new Uint8Array(b), () => u8.fill(1), () => dv.getInt8(0), () => b.slice(0), () => u8.map(x => x), () => new Float64Array(new ArrayBuffer(9)), () => new Uint16Array(new ArrayBuffer(8), 1), () => new Uint8Array(-1), () => u8.with(3, 1), () => new Int8Array(2).set([1, 2, 3]), () => new BigInt64Array([1])]) try { console.log(f()); } catch (e) { console.log(e.name + ": " + e.message); }
u8[0] = 5; u8["1.5"] = 1; u8["-0"] = 2; console.log(u8[0], u8["1.5"], "-0" in u8, Object.keys(u8));
const w = new Int16Array([5, 1, 4, 2, 3]); console.log(w.toSorted(), w.toReversed(), w.with(1, 9), w.at(-1), w.indexOf(4), w.includes(7), w.join("-"), w.slice(1, 3), w.subarray(3), w.findLast(x => x > 3));
w.sort((a, b) => b - a); console.log(w, w.copyWithin(0, 3), w.reverse(), w.fill(7, 1, 2), w.reduce((a, b) => a + b), Array.from(w.entries()).length);
class Mine extends Uint8Array { sum() { return this.reduce((a, b) => a + b, 0); } } const m = Mine.from([1, 2, 3]); console.log(m.map(x => x * 2) instanceof Mine, m.map(x => x * 2).sum(), m.slice(1).constructor.name, m.subarray(1).sum(), m.filter(x => x > 1).length);
console.log(new Uint8ClampedArray([300, -5, 1.5, 2.5, NaN]), new Uint8Array([300, -5, 1.9]), new Int32Array([2 ** 31, 2 ** 32 + 1]), new Uint32Array([-1]), new Float32Array([0.1, 1e40]));
const s = structuredClone({ a: new Uint8Array([1, 2]), m: new Map([[1, { x: new Date(0) }]]), s: new Set("ab"), r: /x/gi, e: new RangeError("r"), n: [, 1], big: 5n }); console.log(s.a, s.m, s.s, s.r, s.e.message, s.n, s.big, s.e instanceof RangeError);
const moved = new ArrayBuffer(8), copy = structuredClone({ moved }, { transfer: [moved] }); console.log(moved.detached, copy.moved.byteLength); try { structuredClone(() => 1); } catch (e) { console.log(e.name); }
{ const x = { name: "loop" }; x.self = x; const y = structuredClone(x); console.log(y.self === y, y !== x); const both = new Uint8Array(4), c = structuredClone([both, new Uint16Array(both.buffer)]); c[0][0] = 1; console.log(c[1][0], c[0].buffer === c[1].buffer); }
console.log(new TextDecoder().decode(new TextEncoder().encode("h\u00e9\u{1F600}\ud800")), btoa("\xff\x00a"), atob("/wBh").length, new TextDecoder("utf-16le").decode(new Uint8Array([65, 0, 66, 0])));
{ const big = new Uint8Array(1 << 20).fill(1); let n = 0; for (let i = 0; i < 40; i++) { const x = big.slice(); x[0] = i; n += x[0]; const y = x.buffer.transfer(); n += y.byteLength; } console.log(n); }
