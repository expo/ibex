// Texts that are the same for Unicode compare as equal, in whatever order their marks stand, and order apart from that as if they were normalized.
const pairs = [['\u1ea5', 'a\u0302\u0301'], ['a\u0323\u0302', 'a\u0302\u0323'], ['\u00c5\u0323', 'A\u0323\u030a'], ['\u0f71\u0f72', '\u0f73'], ['\u1100\u1161', '\uac00'], ['a\u0301\u0323b', 'a\u0323\u0301b'],
  ['\u0829\u0e39\u{1d32a}\u0337', '\u0e39\u0829\u{1d32a}\u0337'], ['x\u0627\u0301\u0655', 'x\u0627\u0655y'], ['\u0dd9\u0dca', '\u0dd9\u0301\u0dca'], ['a', 'a\u0000'], ['', '\u0301'], ['resume', 'r\u00e9sum\u00e9'], ['r\u00e9sum\u00e9', 're\u0301sume\u0301']];
for (const [a, b] of pairs) console.log(a.localeCompare(b), b.localeCompare(a), a.localeCompare(b, 'en'));
const words = ['z', 'a\u0302\u0323', '\u1ead', 'a', '\u00e4', 'A', 'a\u0323', '\u00e5', 'o\u0308', '\u00f6', 'O', 'o'];
console.log(words.sort((a, b) => a.localeCompare(b)).map(w => [...w].map(c => c.codePointAt(0).toString(16)).join('+')).join(' '));
