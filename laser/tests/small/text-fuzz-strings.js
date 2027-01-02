// Seeded random fuzz test comparing tens of thousands of String operations against Node.
// Covers: empty, 1-char, Latin-1 (0..255), wide BMP, surrogate pairs, lone surrogates,
// negative/fractional/NaN/Infinity/past-end indices, self-search, '$' in every position.

let seed = 0x12345678;
const rnd = (n) => {
  seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
  return seed % n;
};

const ALPH = [
  "", "a", "b", "A", "B", " ", "\t", "\n", "\u00a0", "\u2000", "\u3000", "\ufeff",
  "$", "$$", "$&", "$`", "$'", "$1", "$0", "$<x>",
  "\u00b5", "\u00c0", "\u00d7", "\u00df", "\u00e9", "\u00f7", "\u00ff",
  "\u0100", "\u0130", "\u03a3", "\u20ac", "\u4e2d",
  "\ud83d\ude00", "\ud800", "\udc00", "\udbff", "\udfff"
];

const randStr = (maxLen) => {
  const mode = rnd(6);
  if (mode === 0) return "";
  if (mode === 1) return ALPH[rnd(ALPH.length)];
  const len = rnd(maxLen + 1);
  let s = "";
  if (mode === 2) {
    // Pure ASCII small alphabet (triggers overlapping matches / Two-Way / SIMD boundaries)
    for (let i = 0; i < len; i++) s += String.fromCharCode(97 + rnd(3));
  } else if (mode === 3) {
    // Full Latin-1 0..255
    for (let i = 0; i < len; i++) s += String.fromCharCode(rnd(256));
  } else if (mode === 4) {
    // Mixed tokens from ALPH (includes $, spaces, Latin-1 specials, wide, surrogates)
    for (let i = 0; i < len; i++) s += ALPH[rnd(ALPH.length)];
  } else {
    // Wide + Latin-1 mix with repetitive structure
    const ch = ALPH[1 + rnd(ALPH.length - 1)];
    for (let i = 0; i < len; i++) s += rnd(4) ? ch : ALPH[rnd(ALPH.length)];
  }
  return s;
};

const POS = [undefined, NaN, -Infinity, Infinity, -100, -17, -2.7, -1, -0, 0, 0.5, 1, 2.9, 7, 15, 16, 17, 31, 32, 64, 1000];
const randPos = (len) => rnd(3) === 0 ? POS[rnd(POS.length)] : rnd(len + 10) - 5;

let hash = 0;
const mix = (x) => {
  if (typeof x === "string") {
    hash = (Math.imul(hash, 31) + x.length + 17) | 0;
    for (let i = 0; i < x.length; i++) hash = (Math.imul(hash, 31) + x.charCodeAt(i)) | 0;
  } else if (typeof x === "number") {
    hash = (Math.imul(hash, 31) + (Number.isNaN(x) ? 999999 : (x | 0))) | 0;
  } else if (typeof x === "boolean") {
    hash = (Math.imul(hash, 31) + (x ? 3 : 5)) | 0;
  } else {
    hash = (Math.imul(hash, 31) + 13) | 0;
  }
};

// 1. 15,000 random search / slice / trim / case / well-formed cases
for (let t = 0; t < 15000; t++) {
  const s = randStr(45);
  const pat = rnd(3) === 0 && s.length > 0
    ? s.slice(rnd(s.length), rnd(s.length + 1))
    : randStr(18);
  const p = randPos(s.length);
  const q = randPos(s.length);

  mix(s.indexOf(pat, p));
  mix(s.lastIndexOf(pat, p));
  mix(s.includes(pat, p));
  mix(s.startsWith(pat, p));
  mix(s.endsWith(pat, p));
  mix(s.indexOf(s)); // text in itself
  mix(s.lastIndexOf(s));

  mix(s.at(p));
  mix(s.charAt(p));
  mix(s.charCodeAt(p));
  mix(s.codePointAt(p));

  mix(s.slice(p, q));
  mix(s.substring(p, q));
  mix(s.substr(p, q));

  mix(s.trim());
  mix(s.trimStart());
  mix(s.trimEnd());

  mix(s.toUpperCase());
  mix(s.toLowerCase());
  mix(s.isWellFormed());
  mix(s.toWellFormed());
}

// 2. 10,000 random split / replace / replaceAll / pad / repeat / concat cases
for (let t = 0; t < 10000; t++) {
  const s = randStr(36);
  const pat = rnd(3) === 0 && s.length > 0
    ? s.slice(rnd(s.length), rnd(s.length + 1))
    : randStr(8);
  const repl = randStr(10);
  const lim = rnd(5) === 0 ? POS[rnd(POS.length)] : rnd(12);

  const sp = s.split(pat, lim);
  mix(sp.length);
  for (let i = 0; i < sp.length; i++) mix(sp[i]);

  mix(s.replace(pat, repl));
  mix(s.replaceAll(pat, repl));

  // '$' in every position of replacement
  if (t < 2000) {
    const dollars = ["$", "$$", "$&", "$`", "$'", "$0", "$1", "$9", "$01", "$<a", "$<a>", "$x"];
    const d = dollars[rnd(dollars.length)];
    const pos = rnd(repl.length + 1);
    const w = repl.slice(0, pos) + d + repl.slice(pos);
    mix(s.replace(pat, w));
    mix(s.replaceAll(pat, w));
  }

  // Functional replace / replaceAll
  if (t < 2000) {
    mix(s.replace(pat, (m, i, str) => m.length + ":" + i + ":" + str.length));
    mix(s.replaceAll(pat, (m, i) => "[" + i + "]"));
  }

  const targetLen = rnd(60);
  mix(s.padStart(targetLen, repl));
  mix(s.padEnd(targetLen, repl));
  mix(s.repeat(rnd(6)));
  mix(s.concat(pat, repl));
}

// 3. 2,000 random localeCompare & normalize cases
const FORMS = [undefined, "NFC", "NFD", "NFKC", "NFKD"];
for (let t = 0; t < 2000; t++) {
  const a = randStr(20);
  const b = rnd(4) === 0 ? a : randStr(20);
  mix(Math.sign(a.localeCompare(b)));
  mix(a.normalize(FORMS[rnd(FORMS.length)]));
}

console.log("FUZZ_HASH", hash);
