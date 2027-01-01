// What a checker of another model family found in the text coders, and what goes with it: streams cut at every place, with and without `fatal`, in all encodings.
{   // both-decoder-ctor-opt
try { new TextDecoder('utf-8', 5); console.log('ok'); } catch (e) { console.log(e.name); }
}
{   // both-decoder-decode-opt
try { new TextDecoder().decode(new Uint8Array([97]), 5); console.log('ok'); } catch (e) { console.log(e.name); }
}
{   // both-decoder-fatal-left
const d = new TextDecoder('utf-8', { fatal: true });
try { d.decode(new Uint8Array([0xff, 0xc2]), { stream: true }); } catch (e) { console.log(e.name); }
try { console.log(JSON.stringify(d.decode(new Uint8Array([0xa0])))); } catch (e) { console.log(e.name); }
}
{   // both-decoder-fatal-utf16
const d = new TextDecoder('utf-16le', { fatal: true });
try { d.decode(new Uint8Array([0x00, 0xdc, 0x00, 0xd8]), { stream: true }); } catch (e) { console.log(e.name); }
try { console.log(JSON.stringify(d.decode(new Uint8Array([0x00, 0xdc])))); } catch (e) { console.log(e.name); }
}
{   // both-decoder-utf16be
try { console.log(new TextDecoder('utf-16be').encoding); } catch (e) { console.log(e.name); }
}
{   // both-enc-bad-this
try { console.log(Array.from(TextEncoder.prototype.encode.call({}, 'a'))); } catch (e) { console.log(e.name); }
}
{   // both-enc-into-bad-this
try { console.log(JSON.stringify(TextEncoder.prototype.encodeInto.call({}, 'a', new Uint8Array(4)))); } catch (e) { console.log(e.name); }
}
{   // both-enc-getter-bad-this
try { console.log(Object.getOwnPropertyDescriptor(TextEncoder.prototype, 'encoding').get.call({})); } catch (e) { console.log(e.name); }
}
{   // both-textcodec-enum
console.log(
  Object.getOwnPropertyDescriptor(TextEncoder.prototype, 'encode').enumerable,
  Object.getOwnPropertyDescriptor(TextDecoder.prototype, 'decode').enumerable
);
}
{   // x-decoder-fatal-bom
const d = new TextDecoder('utf-8', { fatal: true });
try { d.decode(new Uint8Array([0xff]), { stream: true }); } catch (e) { console.log(e.name); }
console.log(JSON.stringify(d.decode(new Uint8Array([0xef, 0xbb, 0xbf, 0x61]))));
}
let seed = 7; const rnd = (n) => (seed = (seed * 1103515245 + 12345) % 2147483648) % n;
const show = (s) => Array.from(s, (c) => c.codePointAt(0).toString(16)).join(" ");
const pieces = [[0x41], [0xc3, 0xa9], [0xe2, 0x82, 0xac], [0xf0, 0x9f, 0x98, 0x80], [0xef, 0xbb, 0xbf], [0xff, 0xfe], [0xfe, 0xff], [0xd8, 0x3d], [0x3d, 0xd8], [0xde, 0x00], [0x00, 0xde], [0x80], [0xc2], [0xe2, 0x82], [0x00], [0xed, 0xa0, 0x80]];
let sum = 0, thrown = 0;
for (const name of ["utf-8", "utf-16le", "utf-16be", "UnicodeFFFE", "windows-1252"]) for (const fatal of [false, true]) for (const ignoreBOM of [false, true]) {
  const d = new TextDecoder(name, { fatal, ignoreBOM }); const first = [];
  for (let i = 0; i < 400; i++) {
    const bytes = []; for (let k = rnd(5); k >= 0; k--) bytes.push(...pieces[rnd(pieces.length)]); if (rnd(3) === 0) bytes.length = rnd(bytes.length + 1);
    let r; try { r = show(d.decode(new Uint8Array(bytes), { stream: rnd(4) !== 0 })); } catch (e) { r = e.name; thrown++; }
    for (const c of r) sum = (sum * 31 + c.charCodeAt(0)) | 0; if (i < 6) first.push(r);
  }
  console.log(d.encoding, fatal, ignoreBOM, first.join("|"), sum, thrown);
}
const e = new TextEncoder(), dd = new TextDecoder(); const names = []; for (const k in e) names.push(k); for (const k in dd) names.push(k); console.log(names.join(), Object.keys(e).length, Object.keys(TextEncoder.prototype).join());
console.log(e.encoding, dd.encoding, e, structuredCloneSafe(e)); function structuredCloneSafe(x) { try { structuredClone(x); return "cloned"; } catch (y) { return y.name; } }
for (const f of [() => dd.decode.call(e), () => e.encode.call(dd, "a"), () => e.encode.call(null, "a"), () => dd.decode.call({}), () => new TextDecoder("utf-8", null).encoding, () => new TextDecoder("utf-8", "x").encoding, () => dd.decode(new Uint8Array([65]), null)]) { try { console.log(f()); } catch (x) { console.log(x.name); } }
