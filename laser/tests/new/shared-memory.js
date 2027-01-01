// Typed arrays of several kinds that look at the same memory.
const show = (...l) => console.log(l.map(x => typeof x === 'number' ? (Object.is(x, -0) ? '-0' : String(x)) : JSON.stringify(x)).join(' '));

// The bits of a number, by way of two views.
const box = new ArrayBuffer(8), asF = new Float64Array(box), asU = new Uint32Array(box), asB = new Uint8Array(box);
function bits(x) { asF[0] = x; return asU[1] * 4294967296 + asU[0]; }
function swapped(x) { asF[0] = x; const hi = asU[1]; asU[1] = asU[0]; asU[0] = hi; return asF[0]; }
let sum = 0;
for (let i = 0; i < 3000; i++) { sum = (sum + bits(i * 0.5 + 1)) % 1000003; asB[7] ^= 0x80; sum += asF[0] < 0 ? 1 : 2; }
show(sum, bits(1), bits(-0), swapped(swapped(3.25)), asB[0]);

// Rows of a table with numbers of two kinds.
function table(n) {
  const all = new Uint8Array(32 + n * 16), dv = new DataView(all.buffer);
  dv.setUint32(0, n, true); dv.setUint32(4, 32, true);
  for (let i = 0; i < n; i++) { dv.setFloat64(32 + i * 16, 1000 + i * 37 % 1000, true); dv.setUint32(40 + i * 16, i & 7, true); dv.setUint32(44 + i * 16, i % 3, true); }
  return all;
}
function pick(f, u, n, least, mask, out) {
  let k = 0;
  for (let i = 0; i < n; i++) if (u[i * 4 + 3] !== 0 && f[i * 2] >= least && (1 << u[i * 4 + 2] & mask) !== 0 && k < out.length) out[k++] = i;
  return k;
}
const feed = table(500), out = new Uint32Array(120);
function read(all) {
  const dv = new DataView(all.buffer, all.byteOffset, all.byteLength), n = dv.getUint32(0, true), at = dv.getUint32(4, true);
  return pick(new Float64Array(all.buffer, all.byteOffset + at, n * 2), new Uint32Array(all.buffer, all.byteOffset + at, n * 4), n, 1500, 21, out);
}
let picked = 0;
for (let i = 0; i < 40; i++) picked += read(feed);
show(picked, out[0], out[50], out[119], feed.byteOffset, feed.length, feed.buffer.byteLength);

// Parts made before and after somebody asks for the buffer.
const a = new Int32Array(12); for (let i = 0; i < 12; i++) a[i] = i * 3;
const before = a.subarray(2, 9), inner = before.subarray(1, 4);
show(before.byteOffset, inner.byteOffset);
const after = a.subarray(4);
show(a.buffer === before.buffer, inner.buffer === after.buffer, a.buffer.byteLength, after.byteOffset, after.length, inner.byteOffset);
inner[0] = -7; new Int16Array(a.buffer)[8] = 5;
show(a[3], before[1], a[4], after[0], inner[1], inner.length);
const own = new Int32Array(a.buffer); own.fill(9, 1, 3); show(a.join(), own.buffer === a.buffer, own !== a);
own.set(own.subarray(0, 5), 2); show(a.join()); own.copyWithin(6, 0, 3); show(before.join()); show([...inner].join(), a.slice(1, 4).join());
show(new Int32Array(a.buffer, 8, 2).join(), new Uint8Array(a.buffer, 4).length, new Int32Array(a).buffer === a.buffer);
for (const f of [() => new Int32Array(a.buffer, 3), () => new Int32Array(a.buffer, 0, 99), () => new Float64Array(a.buffer, 52), () => new Int32Array(new ArrayBuffer(7))]) try { f(); show('no error'); } catch (e) { show(e.name); }

// Copies that still share, and those that do not.
const [c1, c2, c3] = structuredClone([before, after, a.buffer]);
show(c1.buffer === c2.buffer, c2.buffer === c3, c1.join(), c1.byteOffset, c1 !== before); c1[2] = 77; show(c2[0], a[4]);

// Memory that is given away.
function total(x) { let t = 0; for (let i = 0; i < x.length; i++) t += x[i]; return t; }
let t = 0; for (let i = 0; i < 300; i++) t += total(after) + total(inner); show(t);
const moved = a.buffer.transfer();
show(a.length, before.length, inner.length, after.length, own.length, total(after), after[0] === undefined, a.byteOffset, after.byteOffset, moved.byteLength, new Int32Array(moved).join());
after[0] = 4; show(after[0] === undefined, a.buffer.byteLength, a.buffer === after.buffer);
const one = new ArrayBuffer(16), only = new Float64Array(one); only[1] = 2.5; const next = structuredClone(one, { transfer: [one] }); show(only.length, one.byteLength, new Float64Array(next)[1]);
const lone = new Uint16Array(4), part = lone.subarray(1, 3); lone[1] = 8; const gone = lone.buffer.transfer(8); show(lone.length, part.length, new Uint16Array(gone)[1]);

// Many of them, so that memory is given back meanwhile.
let keep = [];
for (let i = 0; i < 4000; i++) { const b = new Uint8Array(200); b[8] = i; const w = i % 3 ? new Uint32Array(b.buffer, 8, 4) : new Uint32Array(b.buffer).subarray(2); if (i % 500 === 7) keep.push(w); }
show(keep.map(x => x[0] + ':' + x.length + ':' + x.byteOffset + ':' + new Uint8Array(x.buffer)[8]).join());

// One that gets a property, and one of a class of the program.
const odd = new Float32Array(new ArrayBuffer(12), 4); odd.name = 'x'; odd[1] = 1.1; show(odd.name, odd[1], odd.length, odd.byteOffset, total(odd));
class Mine extends Uint8Array { twice(i) { return this[i] * 2; } }
const mine = new Mine(moved, 4, 3); mine[0] = 21; show(mine.twice(0), total(mine), mine.buffer === moved, mine.subarray(1) instanceof Mine);
show(Object.prototype.toString.call(new Float64Array(moved, 0, 1)), ArrayBuffer.isView(own), Array.from(new Uint8Array(moved, 4, 2)).join(), Object.keys(new Uint8Array(moved, 0, 2)).join());
