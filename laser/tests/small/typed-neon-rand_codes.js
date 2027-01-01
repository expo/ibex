// Exhaustive and randomized tests for TextEncoder, TextDecoder (UTF-8, windows-1252, utf-16le, utf-16be,
// streaming cut at every position, BOM handling, fatal mode), encodeInto, btoa, atob.

const enc = new TextEncoder();
const dec = new TextDecoder();
const decFatal = new TextDecoder("utf-8", { fatal: true });
const decBom = new TextDecoder("utf-8", { ignoreBOM: true });

const hashStr = (s) => {
  let h = s.length | 0;
  for (let i = 0; i < s.length; i++) h = (Math.imul(h, 31) + s.charCodeAt(i)) | 0;
  return h >>> 0;
};
const hashBytes = (b) => {
  let h = b.length | 0;
  for (let i = 0; i < b.length; i++) h = (Math.imul(h, 31) + b[i]) | 0;
  return h >>> 0;
};

// 1. All 256 single bytes and all 65536 pairs of bytes through UTF-8 TextDecoder (non-fatal & fatal)!
let h1 = 0, fatalCount = 0;
const b1 = new Uint8Array(1);
for (let x = 0; x < 256; x++) {
  b1[0] = x;
  h1 = (Math.imul(h1, 31) + hashStr(dec.decode(b1))) >>> 0;
  try { decFatal.decode(b1); } catch { fatalCount++; }
}
const b2 = new Uint8Array(2);
let h2 = 0, fatal2 = 0;
for (let x = 0; x < 256; x++) {
  b2[0] = x;
  for (let y = 0; y < 256; y++) {
    b2[1] = y;
    h2 = (Math.imul(h2, 31) + hashStr(dec.decode(b2))) >>> 0;
    try { decFatal.decode(b2); } catch { fatal2++; }
  }
}
console.log("bytes12", h1, fatalCount, h2, fatal2);

// 2. Key 3-byte and 4-byte UTF-8 boundary sequences (overlongs, surrogates ED A0..BF, > U+10FFFF F4 90..BF)
const tricky = [
  [0xc0, 0x80], [0xc1, 0xbf], [0xc2, 0x80], [0xdf, 0xbf],
  [0xe0, 0x80, 0x80], [0xe0, 0x9f, 0xbf], [0xe0, 0xa0, 0x80],
  [0xed, 0x9f, 0xbf], [0xed, 0xa0, 0x80], [0xed, 0xbf, 0xbf], [0xee, 0x80, 0x80],
  [0xf0, 0x80, 0x80, 0x80], [0xf0, 0x8f, 0xbf, 0xbf], [0xf0, 0x90, 0x80, 0x80],
  [0xf4, 0x8f, 0xbf, 0xbf], [0xf4, 0x90, 0x80, 0x80], [0xf5, 0x80, 0x80, 0x80],
  [0xe0, 0xa0, 0x41], [0xf0, 0x90, 0x80, 0x41], [0xf0, 0x90, 0x41],
  [0xef, 0xbb, 0xbf, 0x41], [0xef, 0xbb, 0xbf], [0xef, 0xbb], [0xef],
  [0x80, 0x80, 0x41], [0xc2, 0xc2, 0x80], [0xe0, 0xa0, 0xe0, 0xa0, 0x80],
];
const trickyRes = [];
for (const seq of tricky) {
  const u = new Uint8Array(seq);
  const s = dec.decode(u);
  const sb = decBom.decode(u);
  let f = 0;
  try { decFatal.decode(u); } catch { f = 1; }
  trickyRes.push(s.length + ":" + hashStr(s) + ":" + hashStr(sb) + ":" + f);
}
console.log("tricky", trickyRes.join(" "));

// 3. Random byte sequences of lengths 0..64, decoded both whole and streamed cut at EVERY byte position!
let seed = 0x9e3779b9;
const rng = () => ((seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0));
let hRandUtf8 = 0, streamDiffs = 0;
for (let r = 0; r < 600; r++) {
  const len = r % 40;
  const u = new Uint8Array(len);
  for (let i = 0; i < len; i++) {
    const mode = rng() % 5;
    u[i] = mode === 0 ? (rng() & 127)
         : mode === 1 ? (0x80 | (rng() & 63))
         : mode === 2 ? (0xc0 | (rng() & 63))
         : mode === 3 ? (0xe0 + (rng() % 21))
         : (rng() & 255);
  }
  const whole = dec.decode(u);
  hRandUtf8 = (Math.imul(hRandUtf8, 31) + hashStr(whole)) >>> 0;
  // Cut at every position (1-cut) for shorter ones, and 1-byte-at-a-time streaming!
  const d1 = new TextDecoder();
  let s1 = "";
  for (let i = 0; i < len; i++) s1 += d1.decode(u.subarray(i, i + 1), { stream: true });
  s1 += d1.decode();
  if (s1 !== whole) {
    if (streamDiffs < 5) console.log("STREAM1 DIFF", Array.from(u), "whole:", hashStr(whole), "s1:", hashStr(s1));
    streamDiffs++;
  }
  if (len <= 16) {
    for (let cut = 0; cut <= len; cut++) {
      const d2 = new TextDecoder();
      const s2 = d2.decode(u.subarray(0, cut), { stream: true }) + d2.decode(u.subarray(cut));
      if (s2 !== whole) {
        if (streamDiffs < 5) console.log("STREAM2 DIFF", Array.from(u), "cut:", cut);
        streamDiffs++;
      }
    }
  }
}
console.log("randUtf8", hRandUtf8, "streamDiffs", streamDiffs);

// 4. All BMP code units (0..0xFFFF, including lone surrogates!) + supplementary plane samples through TextEncoder + TextDecoder + encodeInto!
let hUni = 0;
{
  // Test every BMP code unit in blocks of 256 (including D800..DFFF lone surrogates)
  for (let base = 0; base < 65536; base += 256) {
    let s = "";
    for (let i = 0; i < 256; i++) s += String.fromCharCode(base + i);
    const b = enc.encode(s);
    const back = dec.decode(b);
    hUni = (Math.imul(hUni, 31) + hashBytes(b) + hashStr(back)) >>> 0;
  }
  // Supplementary plane code points (0x10000..0x10FFFF sampled + boundaries)
  let sup = "";
  for (let cp = 0x10000; cp <= 0x10ffff; cp += 257) sup += String.fromCodePoint(cp);
  sup += String.fromCodePoint(0x10000, 0x10ffff) + "\ud800a\udfff\ud800\ud800\udc00\udfff";
  const sb = enc.encode(sup);
  const sback = dec.decode(sb);
  hUni = (Math.imul(hUni, 31) + hashBytes(sb) + hashStr(sback)) >>> 0;

  // encodeInto with every room size 0..20 on mixed string (ASCII, 2-byte, 3-byte, surrogate pair, lone surrogate)
  const sample = "aé€😀\ud800z";
  let hInto = 0;
  for (let room = 0; room <= 20; room++) {
    const dest = new Uint8Array(room);
    const res = enc.encodeInto(sample, dest);
    hInto = (Math.imul(hInto, 31) + res.read * 100 + res.written + hashBytes(dest)) >>> 0;
  }
  // Also test view strings (slice > 8 chars) through encode & encodeInto & btoa & atob!
  const longBase = "0123456789abcdef" + "héllo-€-😀-world-0123456789";
  const viewStr = longBase.slice(10, 42);
  const asciiView = "abcdefghijklmnopqrstuvwxyz0123456789".slice(5, 25);
  const vb = enc.encode(viewStr);
  const ab = enc.encode(asciiView);
  const dinto = new Uint8Array(32);
  const ir = enc.encodeInto(viewStr, dinto);
  console.log("unicode", hUni, hInto, hashBytes(vb), hashBytes(ab), ir.read, ir.written, dec.decode(vb) === viewStr);
}

// 5. windows-1252 and utf-16le (including BOM and streaming)
{
  const wdec = new TextDecoder("windows-1252");
  const all256 = new Uint8Array(256);
  for (let i = 0; i < 256; i++) all256[i] = i;
  const ws = wdec.decode(all256);

  const u16dec = new TextDecoder("utf-16le");
  const u16bom = new TextDecoder("utf-16le", { ignoreBOM: true });
  const raw16 = new Uint8Array([0xff, 0xfe, 0x41, 0x00, 0xac, 0x20, 0x3d, 0xd8, 0x00, 0xde]);
  const s16 = u16dec.decode(raw16);
  const s16b = u16bom.decode(raw16);
  // Streaming utf-16le cut at every single byte!
  const d16 = new TextDecoder("utf-16le");
  let s16st = "";
  for (let i = 0; i < raw16.length; i++) s16st += d16.decode(raw16.subarray(i, i + 1), { stream: true });
  s16st += d16.decode();
  console.log("otherEnc", hashStr(ws), s16 === "A€😀", s16b.charCodeAt(0) === 0xfeff, s16st === s16);
}

// 6. btoa and atob: all lengths 0..64, all byte values, whitespace in atob, invalid inputs, view strings
{
  let hB64 = 0;
  for (let len = 0; len <= 40; len++) {
    let s = "";
    for (let i = 0; i < len; i++) s += String.fromCharCode((i * 37 + len * 13) & 255);
    const e = btoa(s);
    const d = atob(" \t\n\f\r" + e + " \r\n");
    if (d !== s) console.log("B64 MISMATCH", len);
    hB64 = (Math.imul(hB64, 31) + hashStr(e)) >>> 0;
  }
  const viewB = "0123456789abcdefghijklmno".slice(4, 20);
  const encV = btoa(viewB);
  const decV = atob(("XXXX" + encV + "YYYY").slice(4, 4 + encV.length));
  let bads = 0;
  for (const bad of ["a", "abcde", "ab=c", "ab===", "ab!d", "\u0100", "a\x0b=="]) {
    try { atob(bad); } catch { bads++; }
  }
  try { btoa("\u0100"); } catch { bads++; }
  console.log("b64", hB64, decV === viewB, bads);
}
