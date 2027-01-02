// Bytes that are no text, or nearly one. Each part prints a sum.
let seed = 12345; const rnd = n => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n };
const sum = l => { let h = 0; for (let i = 0; i < l.length; i++) h = (Math.imul(h, 31) + (typeof l === 'string' ? l.charCodeAt(i) : l[i])) | 0; return h };
const show = x => typeof x === 'string' ? JSON.stringify(x) : ArrayBuffer.isView(x) ? x.constructor.name + '(' + Array.from(x).join() + ')' : x && typeof x === 'object' ? '{' + Object.keys(x).map(k => k + ':' + show(x[k])).join() + '}' : String(x);
const t = f => { try { return show(f()) } catch (e) { return e.name + ': ' + e.message } };
const say = (n, f) => console.log(n, t(f));
const E = new TextEncoder, D = new TextDecoder, F = new TextDecoder('utf-8', { fatal: true }), B = new TextDecoder('utf-8', { ignoreBOM: true });
{ const L = [0, 0x41, 0x7f, 0x80, 0x8f, 0x90, 0x9f, 0xa0, 0xbf, 0xc0, 0xc1, 0xc2, 0xdf, 0xe0, 0xe1, 0xec, 0xed, 0xee, 0xef, 0xf0, 0xf1, 0xf3, 0xf4, 0xf5, 0xff]; let h = 0, bad = 0;
  // the same in the middle of long text, where many bytes are taken at once
  h = bad = 0; for (let k = 0; k < 6000; k++) { const n = rnd(60), b = new Uint8Array(n + 24); for (let i = 0; i < b.length; i++) b[i] = 97 + i % 26; const at = rnd(n + 20); for (let j = 0; j < 1 + rnd(4); j++) b[at + j] = L[rnd(L.length)]; const s = D.decode(b); h = (Math.imul(h, 31) + sum(s) + s.length) | 0; try { if (F.decode(b) !== s) h++ } catch { bad++ } } console.log('in the middle', h, bad);
  h = bad = 0; for (let k = 0; k < 8000; k++) { let s = ''; const n = rnd(50); for (let i = 0; i < n; i++) s += String.fromCodePoint([rnd(128), 128 + rnd(1920), 0x800 + rnd(0xd000), 0x10000 + rnd(0x100000)][rnd(4)]); const b = E.encode(s); if (rnd(2) && b.length) b[rnd(b.length)] = rnd(256); const r = D.decode(b); h = (Math.imul(h, 31) + sum(r) + sum(b)) | 0; try { if (F.decode(b) !== r) h++ } catch { bad++ } } console.log('letters with a wrong byte', h, bad);
  h = bad = 0; for (let k = 0; k < 6000; k++) { const b = new Uint8Array(rnd(70)); for (let i = 0; i < b.length; i++) b[i] = rnd(3) ? 128 + rnd(128) : rnd(256); const r = D.decode(b); h = (Math.imul(h, 31) + sum(r) + r.length) | 0; try { F.decode(b) } catch { bad++ } } console.log('random bytes', h, bad) }
