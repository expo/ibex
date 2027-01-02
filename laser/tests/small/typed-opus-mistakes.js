// What lib_typed.c did wrong. Each line is as in Node now.
const t = (name, f) => { let r; try { r = String(f()) } catch (e) { r = e.name + ': ' + e.message } console.log(name, r) };
const codes = s => Array.from(s, c => c.charCodeAt(0).toString(16)).join();
// nothing is left of the array after the first call, and undefined is no big integer
t('filter of big ones', () => { const a = BigInt64Array.of(1n, 2n, 3n), b = a.buffer; return a.filter((x, i) => { if (i === 0) b.transfer(); return true }).length });
t('filter of numbers', () => { const a = Int16Array.of(1, 2, 3), b = a.buffer; return a.filter((x, i) => { if (i === 0) b.transfer(); return true }).join() });
// a part of what has just been given away
t('subarray', () => { const a = Int16Array.of(1, 2, 3), b = a.buffer; return a.subarray({ valueOf() { b.transfer(); return 1 } }).length });
t('subarray at its end', () => { const a = Int16Array.of(1, 2, 3), b = a.buffer; return a.subarray(1, { valueOf() { b.transfer(); return 2 } }).length });
// one element after the other is read and converted
t('list', () => { const l = { length: 3, 0: { valueOf() { l[1] = 7; return 1 } }, 1: 2, 2: 3 }; return new Int8Array(l).join() });
t('order', () => { const s = []; new Int8Array({ get length() { s.push('length'); return 2 }, get 0() { s.push('0'); return { valueOf() { s.push('v0'); return 1 } } }, get 1() { s.push('1'); return { valueOf() { s.push('v1'); return 1 } } } }); return s.join() });
// marks, odd bytes and halves in streams
t('mark in the middle', () => { const d = new TextDecoder; return codes(d.decode(Uint8Array.of(97), { stream: true }) + d.decode(Uint8Array.of(0xef, 0xbb, 0xbf, 98), { stream: true }) + d.decode()) });
t('odd byte', () => { const d = new TextDecoder('utf-16le'); return codes(d.decode(Uint8Array.of(97, 0, 98), { stream: true }) + d.decode(Uint8Array.of(0))) });
t('odd byte at the end', () => codes(new TextDecoder('utf-16le').decode(Uint8Array.of(97, 0, 98))));
t('half of a pair', () => codes(new TextDecoder('utf-16le').decode(Uint8Array.of(0, 0xd8, 97, 0))));
t('pair in two pieces', () => { const d = new TextDecoder('utf-16le'); return codes(d.decode(Uint8Array.of(0x3d, 0xd8), { stream: true }) + '-' + d.decode(Uint8Array.of(0, 0xde))) });
t('atob', () => atob('a')); t('atob letter', () => atob('a*bc')); t('btoa', () => btoa('\u0100'));
// a species that the program gives to a constructor. This comes last, since nothing is as usual after it.
Object.defineProperty(Int16Array, Symbol.species, { value: Uint8Array, configurable: true });
t('species of the constructor', () => { const a = Int16Array.of(1, 2, 3), l = []; for (const k of ['slice', 'subarray', 'map', 'filter']) { try { const r = a[k](k === 'map' || k === 'filter' ? x => x : 0); l.push(k + ' ' + r.constructor.name + r.length) } catch (e) { l.push(k + ' ' + e.name) } } return l.join() });
