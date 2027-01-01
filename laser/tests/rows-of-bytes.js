// Loops over arrays of bytes: comparing two of them, and decoding UTF-8 into units.
const CHUNK = 64;
function decode(bytes, from, length) {
  let offset = from; const end = offset + length; const units = []; let result = '';
  while (offset < end) {
    const a = bytes[offset++];
    if ((a & 128) === 0) units.push(a);
    else if ((a & 224) === 192) { const b = bytes[offset++] & 63; units.push((a & 31) << 6 | b); }
    else if ((a & 240) === 224) { const b = bytes[offset++] & 63, c = bytes[offset++] & 63; units.push((a & 31) << 12 | b << 6 | c); }
    else if ((a & 248) === 240) {
      const b = bytes[offset++] & 63, c = bytes[offset++] & 63, d = bytes[offset++] & 63; let u = (a & 7) << 18 | b << 12 | c << 6 | d;
      if (u > 65535) { u -= 65536; units.push(u >>> 10 & 1023 | 55296); u = 56320 | u & 1023 } units.push(u);
    } else units.push(a);
    if (units.length >= CHUNK) { result += String.fromCharCode(...units); units.length = 0; }
  }
  if (units.length > 0) result += String.fromCharCode(...units);
  return result;
}
function decode2(bytes) { const units = [7]; let n = 0; for (let i = 0; i < bytes.length; i++) { const x = bytes[i]; if (x < 128) units.push(x); else n++; } return [units.length, n, String.fromCharCode(...units)].join(); }
function decode3(bytes, end) { const units = []; let i = 0; while (i < end) { const x = bytes[i]; if (x < 128) { units.push(x); i++; if (units.length === 10) break } else { units.push(63); i += 2 } } return i + ':' + units.join(' ') }
function same(a, b, off, n) { for (let i = 0; i < n; i++) if (a[i] !== b[off + i]) return i; return -1; }
function same2(a, b, n) { let i = 0; while (i < n) { if (b[i + 3] === a[i]) i++; else break } return i }
function find(records, bytes, off, n) { NEXT: for (const r of records) { const b = r.bytes; for (let j = 0; j < n; j++) if (b[j] !== bytes[off + j]) continue NEXT; return r.name } return null }
class Holder { constructor(b) { this.bytes = b; this.records = []; this.records.push({ bytes: b.slice(0, 5), name: 'five' }, { bytes: b.slice(1, 9), name: 'eight' }, { bytes: b.slice(3, 24), name: 'long' }) } find(off, n) { return find(this.records, this.bytes, off, n) } text(o, n) { return decode(this.bytes, o, n) } }
const enc = new TextEncoder(); const texts = ['', 'a', 'hello', 'exactly8', 'nine char', 'sixteen letters!', 'seventeen letters', 'grüße', 'x'.repeat(63), 'y'.repeat(64), 'z'.repeat(65), 'w'.repeat(130) + 'é' + 'v'.repeat(7), '€uro and 😀 and more text that is long enough', 'ünï', 'abcdefgé', 'abcdefghé', 'Ā'.repeat(9)];
const out = [];
for (let r = 0; r < 30; r++) for (const t of texts) {
  const b = enc.encode(t), pad = new Uint8Array(b.length + 9); pad.fill(200); pad.set(b, 3); const mid = pad.subarray(3, 3 + b.length);
  const l = [decode(b, 0, b.length) === t, decode(pad, 3, b.length) === t, decode(mid, 0, b.length) === t, decode2(b), decode3(b, b.length), same(b, pad, 3, b.length), same(b, pad, 3, b.length + 2), same(b, pad, 2, b.length), same2(b, pad, b.length), same2(b, pad, b.length + 9)];
  if (b.length > 4) { const c = b.slice(); for (const k of [0, 1, 4, b.length >> 1, b.length - 1]) { c[k] ^= 1; l.push(same(c, pad, 3, b.length)); c[k] ^= 1; } }
  if (b.length > 30) { const h = new Holder(b); l.push(h.find(0, 5), h.find(1, 8), h.find(3, 21), h.find(2, 5), h.find(5, 8), h.text(2, 20)); }
  if (r === 0) out.push(l.join('|')); else if (out[texts.indexOf(t)] !== l.join('|')) out.push('changed ' + l.join('|'));
}
console.log(out.join('\n'));
// Other things than bytes, and places that are not there.
console.log(decode([104, 105], 0, 2), decode(new Uint8Array([104, 105]), 0, 5).length, decode(new Uint8ClampedArray([104, 105]), 0, 2), decode(new Int8Array([104, -61, 105]), 0, 3).length, decode(new Uint16Array([104, 300, 105]), 0, 3));
console.log(same([1, 2], [1, 2], 0, 2), same(new Uint8Array(3), new Uint8Array(3), 0, 9), same(new Uint8Array([1, 2]), [0, 1, 2], 1, 2), same(new Uint8Array([255]), new Int8Array([-1]), 0, 1), same(new Uint8Array(3), new Uint8Array(3), -1, 3), same('abc', 'xabc', 1, 3), same(new Uint8Array(4), new Uint8Array(4), 0.5, 3), same2(new Uint8Array(4), new Uint8Array(4), 4));
const push = Array.prototype.push; Array.prototype.push = function (x) { return push.call(this, x === 104 ? 72 : x) };
console.log(decode(enc.encode('hello hhh hhhhhhhhhhhhhhhhhhhhh'), 0, 31)); Array.prototype.push = push;
const shared = new Uint8Array(40).fill(65); const u = shared.subarray(8); console.log(decode(shared, 0, 40), same(shared, u, 0, 32), same(shared, u, 0, 33));
