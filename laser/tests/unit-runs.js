// Loops over the units of a text that count or copy those below 128, and some that only look like it.
function count(str) { const n = str.length; let c = 0, pos = 0; while (pos < n) { let v = str.charCodeAt(pos++); if ((v & 4294967168) === 0) { c++; continue; } else if ((v & 4294965248) === 0) c += 2; else c += 3; } return c; }
function put(str, out, at) { const n = str.length; let o = at, pos = 0; while (pos < n) { let v = str.charCodeAt(pos++); if ((v & 0xffffff80) === 0) { out[o++] = v; continue; } out[o++] = v >> 6 & 31 | 192; out[o++] = v & 63 | 128; } return o; }
function less(str, out) { let o = 0; for (let i = 0; i < str.length; i++) { const v = str.charCodeAt(i); if (v < 128) out[o++] = v; else out[o++] = 1; } return o; }
function part(str, out, from, to) { let o = 0; for (let i = from; i < to; i++) { const v = str.charCodeAt(i); if (v < 128) out[o++] = v; else out[o++] = 2; } return o; }
function wide(str, out) { let o = 0; for (let i = 0; i < str.length; i++) { const v = str.charCodeAt(i); if (v < 256) out[o++] = v; else out[o++] = 3; } return o; }
function putWords(str, out, at) { const n = str.length; let o = at, pos = 0; while (pos < n) { let v = str.charCodeAt(pos++); if ((v & 0xffffff80) === 0) { out[o++] = v; continue; } out[o++] = v >> 6 & 31 | 192; out[o++] = v & 63 | 128; } return o; }
function lessWords(str, out) { let o = 0; for (let i = 0; i < str.length; i++) { const v = str.charCodeAt(i); if (v < 128) out[o++] = v; else out[o++] = 1; } return o; }
function partWords(str, out, from, to) { let o = 0; for (let i = from; i < to; i++) { const v = str.charCodeAt(i); if (v < 128) out[o++] = v; else out[o++] = 2; } return o; }
function wideWords(str, out) { let o = 0; for (let i = 0; i < str.length; i++) { const v = str.charCodeAt(i); if (v < 256) out[o++] = v; else out[o++] = 3; } return o; }
function mask(str) { let c = 0; for (let i = 0; i < str.length; i++) { const v = str.charCodeAt(i); if ((v & 0xff00) === 0) c++; else c += 100; } return c; }
function back(str, out) { let o = 0; for (let i = 0; i < str.length; i++) { const v = str.charCodeAt(i); if (v < 128) out[o--] = v; else o += 5; } return o; }
function twice(str, out) { let o = 0; for (let i = 0; i < str.length; i++) { const v = str.charCodeAt(i); if (v < 128) { out[o++] = v; out[o] = 9; } else o++; } return o; }
function sum(str) { let s = 0; for (let i = 0; i < str.length; i++) { const v = str.charCodeAt(i); if (v < 128) s += v; else s -= 1; } return s; }
const base = "The quick brown fox jumps over the lazy dog, 0123456789 times!"; let h = 0; const mix = (x) => { h = (h * 33 + x) % 2147483647; };
const bytes = new Uint8Array(150), clamped = new Uint8ClampedArray(150), small = new Uint8Array(7), signed = new Int8Array(150), words = new Uint16Array(150);
const all = (l) => { for (let i = 0; i < l.length; i++) mix(l[i] + 200); l.fill(0); };
for (const odd of ["", "é", "\x80", "\x7f", "ÿ", "Ā", "€", "\ud83d\ude00"]) for (let n = 0; n <= base.length; n += n < 20 ? 1 : 7) for (let at = 0; at <= n; at += at < 18 ? 1 : 5) {
  const s = base.slice(0, at) + odd + base.slice(at, n); mix(count(s)); mix(mask(s)); mix(sum(s) + 1000);
  mix(putWords(s, words, 1)); all(words); mix(lessWords(s, words)); all(words); mix(partWords(s, words, 1, n)); mix(wideWords(s, words)); all(words);
  for (const l of [bytes, clamped, small, signed]) { mix(put(s, l, 0)); all(l); mix(put(s, l, 3)); mix(less(s, l)); all(l); mix(part(s, l, 2, n - 1)); mix(wide(s, l)); all(l); mix(twice(s, l)); all(l); mix(back(s, l) + 1000); all(l); }
}
console.log(h, count(""), put("abc", bytes, 148), put("abc", bytes, -2), bytes.join(), putWords("abc", bytes, 1.5), part("abcdef", bytes, 0, 20), part("abcdef", bytes, -3, 4), part("abcdef", bytes, 4, 2), bytes.slice(0, 24).join());
// The same where nothing says what the array is, and where that changes on the way.
class Holder { constructor(b) { this.b = b; this.pos = 0; } write(s) { this.pos = putAny(s, this.b, this.pos); } }
function putAny(str, out, at) { const n = str.length; let o = at, pos = 0; while (pos < n) { const v = str.charCodeAt(pos++); if ((v & 0xffffff80) === 0) { out[o++] = v; continue; } out[o++] = v >> 6 & 31 | 192; out[o++] = v & 63 | 128; } return o; }
const kinds = JSON.parse('["b","b","b","b","b","b","b","b","i","w","l","o","v"]'), made = { b: () => new Uint8Array(new ArrayBuffer(90)), i: () => new Int8Array(90), w: () => new Uint16Array(90), l: () => [], o: () => ({ length: 5 }), v: () => new Uint8Array(new ArrayBuffer(90), 40, 20) };
for (const k of kinds) { const x = new Holder(made[k]()); x.write("some text that is long enough "); x.write("é"); x.write("ab\u00ffcdefghijklmnopq"); console.log(k, x.pos, JSON.stringify(x.b)); }
