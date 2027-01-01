// Texts whose letters all fit into a byte, and bytes that nearly are such a text: all of them are read several at a time.
let seed = 4711; const rnd = n => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n };
const sum = s => { let h = s.length; for (let i = 0; i < s.length; i++) h = (Math.imul(h, 31) + s.charCodeAt(i)) | 0; return h };
const E = new TextEncoder, D = new TextDecoder, F = new TextDecoder('utf-8', { fatal: true });
const one = b => { let s = D.decode(b), h = sum(s); try { h = (h * 3 + sum(F.decode(b))) | 0 } catch (e) { h++ } return h };
for (const share of [1, 2, 3, 8, 40]) {       // one in so many isn't ASCII
  let h = 0, bad = 0; for (let k = 0; k < 1500; k++) { let s = ''; for (let n = rnd(rnd(10) ? 60 : 400); n > 0; n--) s += String.fromCharCode(rnd(share) ? rnd(128) : 128 + rnd(128)); const b = E.encode(s); if (D.decode(b) !== s || F.decode(b) !== s) bad++; h = (Math.imul(h, 31) + one(b)) | 0 }
  console.log('valid', share, h, bad);
  h = 0; for (let k = 0; k < 1500; k++) { let s = ''; for (let n = 1 + rnd(50); n > 0; n--) s += String.fromCharCode(rnd(share) ? rnd(128) : 128 + rnd(128)); const b = E.encode(s); for (let j = 1 + rnd(2); j > 0; j--) b[rnd(b.length)] = [0xc0, 0xc1, 0xc2, 0xc3, 0x80, 0xbf, 0x41, 0xa9][rnd(8)]; h = (Math.imul(h, 31) + one(b)) | 0; h = (h + one(b.subarray(rnd(b.length)))) | 0 }
  console.log('not valid', share, h);
}
{ let h = 0; for (let at = 0; at < 40; at++) for (const w of [[0xc3], [0xa9], [0xc3, 0xa9], [0xc3, 0xc3], [0xc2, 0x7f], [0xc3, 0xa9, 0xa9], [0xc1, 0x80], [0xc3, 0xc0]]) for (const fill of [0x61, 0]) { const b = new Uint8Array(44).fill(97); if (!fill) for (let i = 0; i < 44; i += 2) { b[i] = 0xc3; b[i + 1] = 0x80 + i } b.set(w, at); h = (Math.imul(h, 31) + one(b)) | 0 } console.log('at every place', h) }
{ let h = 0, bad = 0; for (let n = 0; n < 130; n++) for (const K of [Int8Array, Uint8Array, Uint8ClampedArray]) { const a = K.from({ length: n }, () => rnd(256) - (K === Int8Array ? 128 : 0)); a.sort(); for (let i = 1; i < n; i++) if (a[i] < a[i - 1]) bad++; for (const x of a) h = (Math.imul(h, 31) + x) | 0 } console.log('short sorts', h, bad) }
