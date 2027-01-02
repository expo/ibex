// Every method on random texts and places. Prints a sum for each method and each part of the run.
let s = 20261228; const r = (n) => (s = (Math.imul(s, 1103515245) + 12345) >>> 0, (s >>> 8) % n);
// Letters that came with Unicode 14 to 17: the system's library can be older than that of Node.
const newer = (c) => c === 0x19b || c === 0x264 || c === 0x1c89 || c === 0x1c8a || c === 0x2c2f || c === 0x2c5f || c >= 0xa7c0 && c <= 0xa7f4 || c >= 0x270 && c < 0x280 || c >= 0x550 && c < 0x590 || c >= 0x5c0 && c < 0x5d0 || c >= 0x1ad0 && c < 0x1b00 || c >= 0x2090 && c < 0x20a0 || c >= 0xab40 && c < 0xab70;
const sorts = [
  () => 97 + r(3), () => [36, 38, 39, 96, 49, 48, 60, 62, 97][r(9)], () => 128 + r(128), () => 0x3b1 + r(3), () => 0xd800 + r(2), () => 0xdc00 + r(2),
  () => [32, 9, 10, 0xa0, 0xfeff, 0x2028, 0x3000, 0x1680, 0x200a, 0x200b, 0x180e, 11, 12, 13, 8, 14, 0x85][r(17)], () => 65 + r(58), () => { const c = r(65536); return newer(c) ? 120 : c; }, () => 0xe0 + r(32), () => 0xb5 + r(2) * 42,
];
function text(most) {
  const n = r(5) === 0 ? r(2) : r(most), a = sorts[r(sorts.length)], b = sorts[r(sorts.length)], many = r(3); let t = "";
  for (let i = 0; i < n; i++) t += String.fromCharCode(many === 0 ? a() : r(12) ? a() : b());
  return t;
}
const places = [undefined, null, NaN, Infinity, -Infinity, 0, -0, 0.5, -0.5, -0.99, 1.9, "2", "", "x", true, 2 ** 31, 2 ** 32, 2 ** 32 + 1, -(2 ** 32), 2 ** 53, -(2 ** 53), 1e300, -1e300, 4294967295, -1];
const place = (n) => r(4) ? r(n + 4) - (r(3) ? 0 : n + 2) : places[r(places.length)];
let sum = 0, bad = 0;
function add(x) {
  if (typeof x === "string") {
    let q = ""; for (let i = 0; i < x.length; i++) { const c = x.charCodeAt(i); sum = Math.imul(sum ^ c, 16777619) >>> 0; q += String.fromCharCode(c); }
    if (q !== x && bad++ < 5) console.log("not the same text", JSON.stringify(x));
    sum = Math.imul(sum ^ x.length ^ 77, 16777619) >>> 0;
  } else if (Array.isArray(x)) { for (const y of x) add(y); sum = Math.imul(sum ^ x.length, 16777619) >>> 0; }
  else sum = Math.imul(sum ^ (x === undefined ? 5 : x !== x ? 6 : x === true ? 7 : x === false ? 8 : x | 0), 16777619) >>> 0;
}
const part = (t) => { if (r(5) === 0) return text(4); const a = r(t.length + 1); return t.slice(a, a + 1 + r(r(3) ? 4 : 40)); };
const tests = {
  at: (t) => t.at(place(t.length)), charAt: (t) => t.charAt(place(t.length)), charCodeAt: (t) => t.charCodeAt(place(t.length)), codePointAt: (t) => t.codePointAt(place(t.length)),
  slice: (t) => t.slice(place(t.length), place(t.length)), substring: (t) => t.substring(place(t.length), place(t.length)), substr: (t) => t.substr(place(t.length), place(t.length)),
  slice1: (t) => t.slice(place(t.length)), substr1: (t) => t.substr(place(t.length)), substring1: (t) => t.substring(place(t.length)),
  indexOf: (t) => t.indexOf(part(t), place(t.length)), lastIndexOf: (t) => t.lastIndexOf(part(t), place(t.length)), indexOf1: (t) => t.indexOf(part(t)), lastIndexOf1: (t) => t.lastIndexOf(part(t)),
  includes: (t) => t.includes(part(t), place(t.length)), startsWith: (t) => t.startsWith(r(2) ? part(t) : t.slice(0, r(9)), place(t.length)), endsWith: (t) => t.endsWith(r(2) ? part(t) : t.slice(-1 - r(9)), place(t.length)),
  startsAt: (t) => { const a = r(t.length + 1); return t.startsWith(t.slice(a, a + r(20)), a); }, endsAt: (t) => { const a = r(t.length + 1); return t.endsWith(t.slice(a >> 1, a), a); },
  split: (t) => t.split(part(t)), split0: (t) => t.split("", r(3) ? undefined : place(9)), split2: (t) => t.split(part(t), place(5)), split3: (t) => t.split(undefined, r(3)),
  replace: (t) => t.replace(part(t), text(9)), replaceAll: (t) => t.replaceAll(part(t), text(9)), replaceEach: (t) => t.replaceAll(r(9) ? part(t) : "", (m, p, all) => m + p + all.length), replaceOne: (t) => t.replace(part(t), (m, p, all) => p + m + all.at(-1)),
  concat: (t) => t.concat(text(20), r(100), text(9)), concat1: (t) => t.concat(text(20)), concat0: (t) => t.concat(),
  repeat: (t) => t.repeat(r(6)), padStart: (t) => t.padStart(r(80), text(9)), padEnd: (t) => t.padEnd(r(80), r(4) ? text(9) : undefined),
  trim: (t) => t.trim(), trimStart: (t) => t.trimStart(), trimEnd: (t) => t.trimEnd(), upper: (t) => t.toUpperCase(), lower: (t) => t.toLowerCase(),
  well: (t) => t.isWellFormed(), toWell: (t) => t.toWellFormed(), iterate: (t) => [...t], compare: (t) => t.toLowerCase() < t ? 1 : 0,
  nfc: (t) => t.normalize(), nfd: (t) => t.normalize("NFD"), nfkc: (t) => t.normalize("NFKC"), nfkd: (t) => t.normalize("NFKD"),
};
for (const name of Object.keys(tests)) {
  sum = 0; const f = tests[name];
  for (let i = 0; i < 900; i++) add(f(text(9)));
  console.log(name, sum);
}
console.log(bad);
