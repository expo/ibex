// Every pair of bytes by itself, and many threes. codes.js has the same pairs in a row.
let seed = 12345; const rnd = n => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n };
const sum = l => { let h = 0; for (let i = 0; i < l.length; i++) h = (Math.imul(h, 31) + (typeof l === 'string' ? l.charCodeAt(i) : l[i])) | 0; return h };
const show = x => typeof x === 'string' ? JSON.stringify(x) : ArrayBuffer.isView(x) ? x.constructor.name + '(' + Array.from(x).join() + ')' : x && typeof x === 'object' ? '{' + Object.keys(x).map(k => k + ':' + show(x[k])).join() + '}' : String(x);
const t = f => { try { return show(f()) } catch (e) { return e.name + ': ' + e.message } };
const say = (n, f) => console.log(n, t(f));
const E = new TextEncoder, D = new TextDecoder, F = new TextDecoder('utf-8', { fatal: true }), B = new TextDecoder('utf-8', { ignoreBOM: true });
{ let h = 0, bad = 0; const b = new Uint8Array(2); for (let i = 0; i < 65536; i++) { b[0] = i >> 8; b[1] = i & 255; const s = D.decode(b); h = (Math.imul(h, 31) + sum(s) + s.length) | 0; try { F.decode(b) } catch { bad++ } } console.log('pairs of bytes', h, bad) }
{ const L = [0, 0x41, 0x7f, 0x80, 0x8f, 0x90, 0x9f, 0xa0, 0xbf, 0xc0, 0xc1, 0xc2, 0xdf, 0xe0, 0xe1, 0xec, 0xed, 0xee, 0xef, 0xf0, 0xf1, 0xf3, 0xf4, 0xf5, 0xff]; let h = 0, bad = 0; for (const x of L) for (const y of L) for (const z of L) for (const tail of [[], [0x41], [0x80], [0x80, 0x41]]) { const b = new Uint8Array([x, y, z, ...tail]), s = D.decode(b); h = (Math.imul(h, 31) + sum(s) + s.length) | 0; try { if (F.decode(b) !== s) h++ } catch { bad++ } } console.log('threes', h, bad); }
