const WORK = [['aabcabcaabc', 'aabbabcaacc', 0, 9, 0], ['aaaa', 'aa', 0, 9, 3], ['ab', 'abc', 1, 6, 5], ['a', '', -2, 5, 1], ['é😀aé', 'éa', 0, 8, 2], ['bbb', 'bbbb', 2, 5, -4], ['null', 'undefined', 0, 9, 0], ['cab'.repeat(20), 'cab'.repeat(9), 40, 45, 50]];
// Loops that read a text after its end, and before its start, which the training run never did.
const out = [], say = (...a) => out.push(a.map(String).join(' '));
const map = { a: 1, b: 2, c: 4, é: 8, undefined: 1000, null: 2000, '😀': 5 }, bare = Object.assign(Object.create(null), { a: 3, b: 5 }), list = ['x', 'y'], byChar = new Map([['a', 1], [undefined, 77], ['b', 2]]);
function keys(s, from, n) { let r = 0; for (let i = 0; i < n; i++) { const m = map[s[from + i]]; r = r * 3 + (m === undefined ? 7 : m) | 0 } return r }
function bares(s, from, n) { let r = 0; for (let i = 0; i < n; i++) r = (r << 1) ^ (bare[s[from + i]] | 0) & 255; return r }
function same(s, from, c) { let n = 0; while (s[from + n] === c) { n++; if (n > 50) break } return n }
function other(s, from, c) { let n = 0; while (s[from + n] !== c) { n++; if (n > 30) return -1 } return n }
function pair(s, t, n) { let r = 0; for (let i = 0; i < n; i++) { const x = s[i], y = t[i]; r += x === y ? 1 : x == y ? 10 : 100 } return r }
function chosen(s, i, d) { const c = i % 2 ? s[i] : s[d]; return (c === 'a' ? 'A' : map[c]) + ',' + (c in map) + ',' + list[c] + ',' + byChar.get(c) }
function kinds(s, i) { const c = s[i]; switch (c) { case 'a': return 1; case 'b': return 2; case 'é': return 3; case undefined: return 'end'; default: return typeof c } }
function joined(s, n) { let r = ''; for (let i = 0; i < n; i++) { const c = s[i]; if (c === 'b') continue; r += c } return r }
function put(s, n) { const o = {}; for (let i = 0; i < n; i++) o[s[i]] = (o[s[i]] || 0) + 1; return JSON.stringify(o) }
for (const [s, t, from, n, d] of WORK) for (let k = 0; k < 400; k++) {
  const r = [keys(s, from, n), bares(s, from, n), same(s, from, 'a'), same(s, from, s[0]), other(s, from, 'c'), pair(s, t, n), chosen(s, k % s.length + d, 0), kinds(s, k % s.length + d), joined(s, n), put(s, n)];
  if (k > 396) say(k, ...r);
}
console.log(out.join('\n'));
