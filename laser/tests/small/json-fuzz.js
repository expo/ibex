// Fuzzing the repairs in s/json.lsr and s/build.lsr:
// 1. Thousands of 17-to-25-digit numbers near midpoints between adjacent doubles
//    (subnormals, normal boundary, powers of 2 and 10, MAX_VALUE/Infinity boundary),
//    both narrow (Latin-1) and wide (UTF-16), positive and negative, with leading/trailing zeros.
// 2. Truncated UTF-8 error messages cut at every byte offset across 1-, 2-, 3-, 4-byte
//    characters, plus lone surrogates, overlong positions, and ASCII suffixes.
// 3. Property names of every kind (indexes, near-UINT32_MAX, empty, __proto__, @@iterator,
//    private-looking strings, control chars, surrogates, wide chars, escapes, duplicates)
//    through JSON.parse, reviver with context.source, JSON.rawJSON, and JSON.stringify.

let h = 0, total = 0;
function mix(s) {
  for (let i = 0; i < s.length; i++) h = (Math.imul(h, 16777619) ^ s.charCodeAt(i)) >>> 0;
}
function checkNum(s) {
  const a = JSON.parse(s);
  const b = JSON.parse('["語",' + s + ']')[1];
  const want = Number(s);
  if (!Object.is(a, want) || !Object.is(b, want)) {
    throw new Error("mismatch for " + s + ": got " + a + " / " + b + " want " + want);
  }
  const rs = JSON.stringify(a);
  mix(Object.is(a, -0) ? "-0" : rs);
  total++;
}

// 1. Midpoints across exponents from subnormals (-1075) to MAX_VALUE (+970)
// Exact midpoint between adjacent doubles is (2*m + 1) * 2^q where q = max(power, 1) - 1076.
let seed = 0x51a7c3d1;
const next = () => (seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0);

const exponents = [
  -1075, -1074, -1073, -1072, -1050, -1025, -1024, -1023, -1022,
  -900, -700, -500, -300, -100, -54, -53, -52, -25, -10, -4, -3, -2, -1,
  0, 1, 2, 3, 4, 10, 22, 23, 24, 52, 53, 100, 300, 600, 969, 970
];
const mantissas = [
  0n, 1n, 2n, 3n,
  (1n << 52n) - 2n, (1n << 52n) - 1n,
  (1n << 52n), (1n << 52n) + 1n, (1n << 52n) + 2n,
  (1n << 53n) - 2n, (1n << 53n) - 1n
];

for (const q of exponents) {
  const factor = q < 0 ? 5n ** BigInt(-q) : 2n ** BigInt(q);
  const baseExp = q < 0 ? q : 0;
  for (let mi = 0; mi < mantissas.length; mi++) {
    const m = mantissas[mi];
    if (q === -1075 && m >= (1n << 52n)) continue;
    if (q > -1075 && m < (1n << 52n)) continue;
    const mid = (2n * m + 1n) * factor;
    const str = mid.toString();
    const sciExp = baseExp + str.length - 1;
    // Exact midpoint and neighbors at 17..25 digits, plus full midpoint +/- 1 ULP of decimal
    for (let len = 17; len <= 25; len++) {
      if (len > str.length) {
        const padded = str + "0".repeat(len - str.length);
        checkNum(padded[0] + "." + padded.slice(1) + "e" + sciExp);
        checkNum("-" + padded[0] + "." + padded.slice(1) + "e" + sciExp);
      } else {
        const pre = BigInt(str.slice(0, len));
        for (const d of [-1n, 0n, 1n]) {
          const v = (pre + d).toString();
          const e = baseExp + str.length - len;
          checkNum(v + "e" + e);
          if (v.length > 1) checkNum("-" + v[0] + "." + v.slice(1) + "e" + (e + v.length - 1));
        }
      }
    }
    // Exact midpoint, just below, and just above (with sticky digit past 800 digits)
    checkNum(str + "e" + baseExp);
    checkNum((mid - 1n).toString() + "e" + baseExp);
    checkNum((mid + 1n).toString() + "e" + baseExp);
    checkNum(str[0] + "." + str.slice(1) + "0".repeat(820) + "1e" + sciExp);
  }
}

// Random 17..25 digit numbers around random binary midpoints
for (let i = 0; i < 1500; i++) {
  const power = next() % 2047;
  const hi = next() & 0xfffff;
  const lo = next();
  const sig = (power > 0 ? (1n << 52n) : 0n) | (BigInt(hi) << 32n) | BigInt(lo);
  const q = Math.max(power, 1) - 1076;
  const factor = q < 0 ? 5n ** BigInt(-q) : 2n ** BigInt(q);
  const mid = (2n * sig + 1n) * factor;
  const s = mid.toString();
  const len = 17 + (next() % 9);
  const e = (q < 0 ? q : 0) + s.length - len;
  const pre = len <= s.length ? BigInt(s.slice(0, len)) : BigInt(s + "0".repeat(len - s.length));
  const delta = BigInt((next() % 3) - 1);
  const digits = (pre + delta).toString();
  const sign = (next() & 1) ? "-" : "";
  const fmt = next() % 3;
  if (fmt === 0) checkNum(sign + digits + "e" + e);
  else if (fmt === 1) checkNum(sign + digits[0] + "." + digits.slice(1) + "e" + (e + digits.length - 1));
  else checkNum(sign + "0." + "0".repeat(next() % 25) + digits + "e" + (e + digits.length + (next() % 1 ? 0 : 0)));
}
console.log("numbers", total, h);

// 2. Texts cut at every byte offset (UTF-8 truncation in s_finish_utf8 via diagnostics)
let msgCount = 0, msgOk = 0;
const chars = ["a", "é", "ñ", "漢", "€", "😀", "🌀", "\ud800", "\udfff"];
for (const ch of chars) {
  for (let pad = 0; pad < 24; pad++) {
    const s = "x".repeat(pad) + ch.repeat(45);
    try { null[s]; } catch (e) {
      msgCount++;
      if (e.name === "TypeError" && e.message.startsWith("Cannot read properties of null") && e.message.length > 40) msgOk++;
    }
    try { null[s] = 1; } catch (e) {
      msgCount++;
      if (e.name === "TypeError" && e.message.startsWith("Cannot set properties of null") && e.message.length > 40) msgOk++;
    }
    try {
      JSON.stringify(new Proxy({}, {
        ownKeys: () => ["k"],
        getOwnPropertyDescriptor: () => ({ get: s })
      }));
    } catch (e) {
      msgCount++;
      if (e.name === "TypeError" && e.message.startsWith("Getter must be a function: ")) msgOk++;
    }
  }
}
console.log("messages", msgCount, msgOk);

// 3. Names of every kind through parse, reviver (with context.source), rawJSON, stringify
const allNames = [
  "", "0", "1", "00", "01", "-0", "4294967294", "4294967295", "4294967296",
  "__proto__", "constructor", "toString", "valueOf", "toJSON", "length", "rawJSON",
  "@@iterator", "@@toStringTag",
  "\u0000", "\u0001", "\u0002", "\u00010:", "\u00010:#a", "\u00020:", "\u00011:", "\u000199:#x",
  "\u00010:plain", "\u00010:#語", "\u00021:#読", "\u01010:#a", "\u02010:",
  "\u001f", "\"", "\\", "\\\"", "\n", "\r", "\t", "\b", "\f",
  "é", "€", "漢", "😀", "\ud800", "\udc00", "\ud800a", "a\udc00", "\udc00\ud800",
  "a".repeat(8), "a".repeat(9), "a".repeat(16), "a".repeat(17), "漢".repeat(10)
];
let nameHash = 0;
function mixName(s) {
  for (let i = 0; i < s.length; i++) nameHash = (Math.imul(nameHash, 31) + s.charCodeAt(i)) >>> 0;
}
// Build JSON with all names, test twice to exercise form_json and name cache
const pairs = allNames.map((k, i) => JSON.stringify(k) + ":" + (i % 5 === 0 ? (i + ".50") : i % 5 === 1 ? JSON.stringify(k) : i % 5 === 2 ? "true" : i % 5 === 3 ? "null" : "[]"));
const objJson = "{" + pairs.join(",") + "}";
const arrJson = "[" + objJson + "," + objJson + "]";
const p1 = JSON.parse(arrJson);
const s1 = JSON.stringify(p1);
const s2 = JSON.stringify(p1, null, 0);
const s3 = JSON.stringify(p1, (k, v) => v);
if (s1 !== s2 || s1 !== s3) throw new Error("stringify paths disagree");
mixName(s1);
// With reviver checking context.source and duplicates
const dupJson = "{" + allNames.map((k, i) => JSON.stringify(k) + ":" + i).join(",") + "," + allNames.slice(0, 10).map((k, i) => JSON.stringify(k) + ":" + (i + 1000) + ".0").join(",") + "}";
const sources = [];
const p2 = JSON.parse(dupJson, function (k, v, ctx) {
  if (ctx && "source" in ctx) sources.push(k + "=" + ctx.source);
  return typeof v === "number" && k === "0" ? JSON.rawJSON(ctx.source) : v;
});
mixName(JSON.stringify(p2));
mixName(JSON.stringify(p2, null, 0));
mixName(sources.join("|"));
console.log("names", allNames.length, sources.length, nameHash);
