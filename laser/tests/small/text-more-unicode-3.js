// Every character that there is, alone and between others, in each case and form.
// What is newer than Unicode 13 is left out, in some places with its neighbours: the system's library can be older than that of Node.
const newer = [[0x19b, 0x19b], [0x264, 0x264], [0x1c89, 0x1c8a], [0x2c2f, 0x2c5f], [0xa7c0, 0xa7f4], [0x10570, 0x105e4], [0x10781, 0x107ba], [0x10d50, 0x10d85], [0x11383, 0x113c8], [0x16121, 0x16128], [0x16d68, 0x16d6a], [0x16ea0, 0x16ed3], [0x1ccd6, 0x1ccf9], [0x1e030, 0x1e06d], [0x270, 0x27f], [0x550, 0x58f], [0x5c0, 0x5cf], [0x1ad0, 0x1aff], [0x2090, 0x209f], [0xab40, 0xab6f], [0x107b0, 0x107bf], [0x10ec0, 0x10eff], [0x1b120, 0x1b12f], [0x1d120, 0x1d12f], [0x1d250, 0x1d25f], [0x1d280, 0x1d28f], [0x1d6a0, 0x1d6af], [0x1df40, 0x1dfff]];
const mix = (h, t) => { for (let i = 0; i < t.length; i++) h = Math.imul(h ^ t.charCodeAt(i), 16777619) >>> 0; return Math.imul(h ^ t.length, 16777619) >>> 0; };
const sums = (from, to) => {
  const h = [1, 2, 3, 4, 5, 6, 7, 8, 9];
  for (let c = from; c < to; c++) {
    if (newer.some(([a, b]) => c >= a && c <= b)) continue;
    const t = String.fromCodePoint(c), u = "aé" + t + "Zж" + t;
    h[0] = mix(h[0], t.toUpperCase()); h[1] = mix(h[1], t.toLowerCase()); h[2] = mix(h[2], u.toUpperCase()); h[3] = mix(h[3], u.toLowerCase());
    h[4] = mix(h[4], t.normalize()); h[5] = mix(h[5], u.normalize("NFD")); h[6] = mix(h[6], u.normalize("NFKC")); h[7] = mix(h[7], t.normalize("NFKD")); if (c < 0x500 || c >= 0x1e00 && c < 0x2000 || c >= 0x3000 && c < 0xa000) h[8] = mix(h[8], ("aΣ" + t + "bΣ").toLowerCase() + ("ΑΣ" + t).toLowerCase());
  }
  return h.join(" ");
};
for (let at = 0xe000; at < 0x20000; at += 1024) console.log(at.toString(16), sums(at, at + 1024));
console.log(sums(0x2f800, 0x2fa20), sums(0xe0000, 0xe0200), sums(0x10ff00, 0x110000));
